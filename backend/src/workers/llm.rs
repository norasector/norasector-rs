//! Optional workers talk to the same HTTP API as other clients. Only the
//! inference request goes to the configured model host.
mod radio;

use crate::config::{Catalog, directory, number, optional, setting};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

struct Worker {
    api: String,
    key: String,
    client: Client,
    model: Client,
    prompt: String,
    catalog: Arc<Catalog>,
    system: u32,
    claude: bool,
}

pub async fn run(mode: &str, catalog: Arc<Catalog>) -> Result<()> {
    let analyzer = mode == "analyzer";
    let seconds = if analyzer {
        number("ANALYZER_INTERVAL", 3600u64)?
    } else {
        number("SUMMARIZER_INTERVAL", 180)?
    };
    let key = optional("API_KEY").context("set API_KEY for this worker")?;
    let claude = match setting("LLM_PROVIDER", "ollama").as_str() {
        "ollama" => false,
        "claude" => {
            ensure!(
                optional("CLAUDE_API_KEY").is_some(),
                "missing CLAUDE_API_KEY"
            );
            true
        }
        _ => anyhow::bail!("expected ollama or claude"),
    };
    let path = setting("PROMPT_FILE", &format!("{}/{mode}.md", directory()));
    let prompt = match std::fs::read_to_string(&path) {
        Ok(prompt) => prompt,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && optional("PROMPT_FILE").is_none() => {
            if analyzer {
                "Identify only explicitly repeated radio unit call signs, never personal names. \
                 Return JSON with alias, role, department, confidence (0 to 1), reasoning. \
                 Use an empty alias if uncertain."
            } else {
                "Summarize notable incidents in these scanner transcripts in Markdown. \
                 Do not speculate or include personal details. If none, say No significant incidents."
            }.into()
        }
        Err(e) => return Err(e.into()),
    };
    let worker = Worker {
        api: setting("API_URL", "http://127.0.0.1:8090")
            .trim_end_matches('/')
            .into(),
        key,
        claude,
        client: Client::builder().timeout(Duration::from_secs(30)).build()?,
        model: Client::builder()
            .timeout(Duration::from_secs(180))
            .build()?,
        prompt,
        system: number("SYSTEM_ID", catalog.primary())?,
        catalog,
    };
    loop {
        let result = if analyzer {
            worker.analyze().await
        } else {
            worker.summarize().await
        };
        if seconds == 0 {
            return result;
        }
        if let Err(error) = result {
            tracing::warn!(%error,mode,"Worker cycle failed");
        }
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    }
}
impl Worker {
    async fn get(&self, path: &str) -> Result<Value> {
        Ok(self
            .client
            .get(format!("{}{path}", self.api))
            .header("x-api-key", &self.key)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    async fn post(&self, path: &str, items: &[Value]) -> Result<()> {
        if !items.is_empty() {
            self.client
                .post(format!("{}{path}", self.api))
                .header("x-api-key", &self.key)
                .json(items)
                .send()
                .await?
                .error_for_status()?;
        }
        Ok(())
    }
    async fn generate(&self, instructions: &str, input: &Value) -> Result<String> {
        let (req, pointer) = if self.claude {
            let request = self
                .model
                .post("https://api.anthropic.com/v1/messages")
                .header(
                    "x-api-key",
                    optional("CLAUDE_API_KEY").context("missing Claude key")?,
                )
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": setting("CLAUDE_MODEL","claude-haiku-4-5-20251001"),
                    "max_tokens": 2048,
                    "system": instructions,
                    "messages": [{"role": "user", "content": input.to_string()}]
                }));
            (request, "/content/0/text")
        } else {
            let host = setting("OLLAMA_URL", "http://127.0.0.1:11434");
            let request = self
                .model
                .post(format!("{}/api/generate", host.trim_end_matches('/')))
                .json(&json!({
                    "model": setting("OLLAMA_MODEL","llama3.1:8b-instruct-q3_K_M"),
                    "stream": false, "think": number("OLLAMA_THINK",false)?,
                    "system": instructions, "prompt": input.to_string()
                }));
            (request, "/response")
        };
        let response: Value = req.send().await?.error_for_status()?.json().await?;
        Ok(response
            .pointer(pointer)
            .and_then(Value::as_str)
            .context("missing model output")?
            .trim()
            .to_owned())
    }
    fn names(&self) -> Result<HashMap<u32, String>> {
        let system = self
            .catalog
            .systems
            .iter()
            .find(|s| s.id == self.system)
            .context("unknown SYSTEM_ID")?;
        Ok(system
            .departments
            .values()
            .flat_map(|d| {
                d.channels
                    .iter()
                    .filter(|c| !c.encrypted)
                    .map(|c| (c.tgid, format!("{} - {}", d.name, c.name)))
            })
            .collect())
    }
    async fn summarize(&self) -> Result<()> {
        let system = self
            .catalog
            .systems
            .iter()
            .find(|s| s.id == self.system)
            .context("unknown SYSTEM_ID")?;
        let names = self.names()?;
        let previous = self.get("/summary").await?;
        let incidents = self.get("/incidents").await?;
        let cutoff = Utc::now() - chrono::Duration::seconds(number("SUMMARIZER_WINDOW", 300)?);
        let mut pending = vec![];
        let mut groups = self.catalog.region.summary_groups.clone();
        if groups.is_empty() {
            groups.insert(
                "local".to_string(),
                system.departments.keys().cloned().collect(),
            );
        }
        for (group, depts) in groups {
            let tgids = depts
                .iter()
                .filter_map(|name| system.departments.get(name))
                .flat_map(|d| &d.channels)
                .filter(|c| {
                    !c.encrypted
                        && (c.tag.is_empty()
                            || matches!(
                                c.tag.as_str(),
                                "Law Dispatch"
                                    | "Law Tac"
                                    | "Law Talk"
                                    | "Fire Dispatch"
                                    | "Fire-Tac"
                                    | "Fire-Talk"
                                    | "EMS Dispatch"
                                    | "EMS-Tac"
                                    | "Emergency Ops"
                            ))
                })
                .map(|c| c.tgid.to_string())
                .collect::<Vec<_>>()
                .join(",");
            if tgids.is_empty() {
                continue;
            }
            let recent = self
                .get(&format!(
                    "/api/recordings/recent?system_id={}&limit=500&tgids={tgids}",
                    self.system
                ))
                .await?;
            pending.push((group, recent));
        }
        // Fetch every group before taking the journal snapshot. Model latency
        // must not leave later groups with calls newer than the radio evidence.
        let radio = radio::Journal::load(self.system, cutoff, Utc::now()).await;
        let mut results = vec![];
        for (group, recent) in pending {
            let rows = radio.transcripts(
                recent.as_array().context("invalid recordings")?,
                &names,
                cutoff,
            );
            if rows.len() < 2
                && !rows
                    .iter()
                    .any(|r| r["radio"]["priority_broadcast"] == true)
            {
                continue;
            }
            let prior = previous
                .as_array()
                .and_then(|a| a.iter().find(|s| s["group_name"] == group))
                .map(|s| &s["summary"]);
            let mut input = json!({"region":group,"previous":prior,"transcriptions":rows});
            if group == "seattle" {
                input["incidents"] = incidents.clone();
            }
            let mut prompt = self
                .prompt
                .lines()
                .filter_map(|line| {
                    if let Some(rest) = line.strip_prefix("{{#if group \"seattle\"}}") {
                        (group == "seattle").then(|| rest.trim_end_matches("{{/if}}"))
                    } else {
                        Some(line)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let marked = rows.iter().filter(|r| r.get("radio").is_some()).count();
            if marked != 0 {
                tracing::info!(%group, marked, calls = rows.len(), "Blotter radio context");
                prompt.push_str(radio::GUIDANCE);
            }
            let answer = self.generate(&prompt, &input).await?;
            results.push(json!({"system_id":self.system,"group_name":group,"summary":answer,"transcription_count":rows.len(),
                "window_start":rows[0]["timestamp"],"window_end":rows.last().unwrap()["timestamp"],"created_at":Utc::now()}));
        }
        self.post("/summary", &results).await
    }
    async fn excluded(&self) -> Result<HashSet<u32>> {
        let mut skipped = HashSet::new();
        for state in ["aliases", "pending", "rejected"] {
            let mut page = 1;
            loop {
                let path = if state == "aliases" {
                    "/api/talkers/aliases".into()
                } else {
                    format!("/api/talkers/proposals?status={state}&page={page}&page_size=100")
                };
                let payload = self.get(&path).await?;
                let rows = payload.as_array().context("missing talkers")?;
                for p in rows {
                    if p["system_id"] != self.system {
                        continue;
                    }
                    if state == "rejected"
                        && let Some(when) = p["created_at"]
                            .as_str()
                            .and_then(|s| s.parse::<DateTime<Utc>>().ok())
                        && Utc::now() - when > chrono::Duration::days(7)
                    {
                        continue;
                    }
                    if let Some(id) = p["src_id"].as_u64() {
                        skipped.insert(id as u32);
                    }
                }
                if state == "aliases" || rows.len() < 100 {
                    break;
                }
                page += 1;
            }
        }
        Ok(skipped)
    }
    async fn analyze(&self) -> Result<()> {
        let skipped = self.excluded().await?;
        let names = self.names()?;
        let (low, high) = bounds(&setting("SRC_ID_FILTER", ""))?;
        let min = number("MIN_RECORDINGS", 20usize)?;
        let batch = number("BATCH_SIZE", 20usize)?;
        ensure!(
            min > 0 && batch > 0,
            "expected positive MIN_RECORDINGS and BATCH_SIZE"
        );
        let mut evidence = BTreeMap::<u32, Evidence>::new();
        let mut cursor = String::new();
        loop {
            let path = format!(
                "/api/transcribe/recordings?system_id={}&limit=200&single_src=true&has_transcription=true&src_id_min={low}&src_id_max={high}{cursor}",
                self.system
            );
            let body = self.get(&path).await?;
            for row in body["recordings"]
                .as_array()
                .context("missing recordings")?
            {
                let (Some(src), Some(tg)) = (row["source_ids"][0].as_u64(), row["tgid"].as_u64())
                else {
                    continue;
                };
                let (src, tg) = (src as u32, tg as u32);
                let allowed = &self.catalog.region.analyzer_tgids;
                if skipped.contains(&src)
                    || !names.contains_key(&tg)
                    || (!allowed.is_empty() && !allowed.contains(&tg))
                {
                    continue;
                }
                let bucket = evidence.entry(src).or_default();
                bucket.count += 1;
                let items = bucket.channels.entry(tg).or_default();
                if items.len() < batch {
                    items.push(json!({"tgid":tg,"channel":names[&tg],"timestamp":row["timestamp"],"transcription":row["transcription"],"file_url":row["file_url"]}));
                }
            }
            if body["has_more"] != true {
                break;
            }
            let next = format!(
                "&before={}",
                body["next_cursor"]
                    .as_str()
                    .context("missing cursor")?
                    .replace('+', "%2B")
            );
            ensure!(next != cursor, "cursor did not advance");
            cursor = next;
        }
        for (src, data) in evidence {
            if data.count < min {
                continue;
            }
            let mut samples = data.select(batch);
            let mut input = samples.clone();
            for row in &mut input {
                row.as_object_mut().unwrap().remove("file_url");
            }
            let response = self
                .generate(
                    &self.prompt,
                    &json!({"region":self.catalog.region.name,"src_id":src,"transcripts":input}),
                )
                .await?;
            let Ok(reply) = serde_json::from_str::<Value>(
                response
                    .trim_start_matches("```json")
                    .trim_matches('`')
                    .trim(),
            ) else {
                continue;
            };
            let alias = reply["alias"].as_str().unwrap_or("").trim();
            if alias.is_empty()
                || alias.to_lowercase().starts_with("unknown")
                || alias.chars().count() > 128
            {
                continue;
            }
            let confidence = reply["confidence"].as_f64().unwrap_or(0.).clamp(0., 1.);
            let reason = reply["reasoning"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| reply["reasoning"].to_string());
            samples.truncate(5);
            let proposal = json!({"src_id":src,"system_id":self.system,"proposed_alias":alias,"proposed_role":reply["role"],
                "proposed_department":reply["department"],"confidence":confidence,"reasoning":reason,"evidence_recordings":samples,
                "status":if confidence<0.5{"rejected"}else{"pending"}});
            self.post("/api/talkers/proposals", &[proposal]).await?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Evidence {
    count: usize,
    channels: BTreeMap<u32, Vec<Value>>,
}
impl Evidence {
    fn select(&self, n: usize) -> Vec<Value> {
        (0..n)
            .flat_map(|index| self.channels.values().filter_map(move |v| v.get(index)))
            .take(n)
            .cloned()
            .collect()
    }
}
fn bounds(s: &str) -> Result<(i32, i32)> {
    if s.is_empty() {
        return Ok((1, i32::MAX));
    }
    let (lo, hi) = if let Some(min) = s.strip_prefix(">=") {
        (min.trim().parse()?, i32::MAX)
    } else if let Some(max) = s.strip_prefix("<=") {
        (1, max.trim().parse()?)
    } else {
        let (a, b) = s.split_once('-').context("expected min-max, >=n or <=n")?;
        (a.trim().parse()?, b.trim().parse()?)
    };
    ensure!(lo <= hi, "invalid SRC_ID_FILTER");
    Ok((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_round_robin() {
        let data = Evidence {
            count: 4,
            channels: BTreeMap::from([
                (1, vec![json!(1), json!(2), json!(3)]),
                (2, vec![json!(4)]),
            ]),
        };
        assert_eq!(data.select(3), vec![json!(1), json!(4), json!(2)]);
        assert_eq!(bounds(">=42").unwrap(), (42, i32::MAX));
        assert!(bounds("20-10").is_err());
    }
}
