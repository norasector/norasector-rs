//! Correlate completed calls with the receiver's time-stamped P25 journal.
//! Current live patch membership cannot tell us who shared an earlier call.
use crate::config::optional;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use flate2::bufread::GzDecoder;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, ErrorKind, Read},
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

#[cfg(test)]
mod tests;

pub(super) const GUIDANCE: &str = "
Radio context applies only to the attached transmission. Give priority_broadcast
(a detected three-beep dispatch alert) and air_held (routine radio traffic restricted) extra attention.
emergency_bit is a separate radio signal. A patch shares audio across channels.
None of these signals establishes an incident, its severity, or who is in danger.
Only report incidents supported by the words. Keep field names out of the summary.
Never treat repeated audio on patched channels as independent confirmation.";

const BUCKET: i64 = 900_000;
const MAX_BUFFER_MS: i64 = 180;
const JITTER_MS: i64 = 25;

#[derive(Deserialize)]
struct Batch {
    version: u8,
    system: u32,
    site: String,
    session: Uuid,
    sequence: u64,
    queue_drops: u64,
    write_drops: u64,
    records: Vec<Record>,
}

#[derive(Deserialize)]
struct Status {
    unix_ms: i64,
    links: Vec<(u16, u32, u32)>,
    held: Vec<(u32, u64, u64)>,
}

#[derive(Deserialize)]
struct Voice {
    unix_ms: i64,
    sample: u64,
    nac: u16,
    group: u32,
    src: u32,
    ms: i64,
    #[serde(default)]
    tone_onset_ms: i64,
    emergency: bool,
    #[serde(skip)]
    priority: bool,
    #[serde(skip)]
    status: Option<Arc<Status>>,
    #[serde(skip)]
    segment: usize,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Record {
    Status(Status),
    Voice(Voice),
    PriorityBroadcast {
        sample: u64,
        nac: u16,
        group: u32,
    },
    #[serde(other)]
    Other,
}

#[derive(Default)]
pub(super) struct Journal {
    voice: Vec<Voice>,
}

impl Journal {
    pub async fn load(system: u32, cutoff: DateTime<Utc>, now: DateTime<Utc>) -> Self {
        let Some(dir) = optional("SUMMARIZER_SIGNALS") else {
            return Self::default();
        };
        let result = tokio::task::spawn_blocking(move || {
            Self::read(
                Path::new(&dir),
                system,
                cutoff.timestamp_millis(),
                now.timestamp_millis(),
            )
        })
        .await;
        match result {
            Ok(Ok(journal)) => journal,
            _ => {
                tracing::warn!(
                    system,
                    "Signal history unavailable, using recording metadata only"
                );
                Self::default()
            }
        }
    }

    fn read(dir: &Path, system: u32, cutoff: i64, now: i64) -> Result<Self> {
        let site = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix(&format!("{system}-")))
            .filter(|s| matches!(*s, "primary" | "fallback"))
            .context("expected a system-site signal directory")?;
        // At most the current and previous 15-minute segments. Older calls
        // in a custom long summary window can still use API speaker flags.
        let first = (cutoff - 2000).max(now - BUCKET);
        let mut batches = Vec::new();
        let mut budget = 128 << 20;
        for file in fs::read_dir(dir)? {
            let file = file?;
            let name = file.file_name();
            let Some((bucket, id)) = name
                .to_str()
                .and_then(|s| s.strip_prefix("signals-"))
                .and_then(|s| s.strip_suffix(".jsonl.gz"))
                .and_then(|s| s.split_once('-'))
            else {
                continue;
            };
            let Ok(bucket) = bucket.parse::<i64>() else {
                continue;
            };
            if bucket % BUCKET != 0
                || bucket < first.div_euclid(BUCKET) * BUCKET
                || bucket > now
                || Uuid::parse_str(id).is_err()
                || !file.file_type()?.is_file()
            {
                continue;
            }
            let mut reader = BufReader::new(File::open(file.path())?);
            let mut buf = Vec::new();
            // Each append is an independent gzip member. Require its checksum
            // before using it. A concurrent, unfinished append can wait a cycle.
            while !reader.fill_buf()?.is_empty() {
                buf.clear();
                let n = match GzDecoder::new(&mut reader)
                    .take(1 << 20)
                    .read_to_end(&mut buf)
                {
                    Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
                    result => result?,
                };
                ensure!(n < 1 << 20 && n <= budget, "signal window too large");
                budget -= n;
                let mut batch: Batch = serde_json::from_slice(&buf)?;
                ensure!(
                    batch.version == 1 && batch.system == system && batch.site == site,
                    "signal source mismatch"
                );
                if batch.queue_drops != 0 || batch.write_drops != 0 {
                    continue;
                }
                batch.records.retain(|r| match r {
                    Record::Status(s) => (first..=now).contains(&s.unix_ms),
                    Record::Voice(v) => {
                        (first..=now).contains(&v.unix_ms) && (1..=MAX_BUFFER_MS).contains(&v.ms)
                    }
                    Record::PriorityBroadcast { .. } => true,
                    Record::Other => false,
                });
                batch.records.shrink_to_fit();
                batches.push(batch);
            }
        }
        Ok(Self::index(batches))
    }

    fn index(mut batches: Vec<Batch>) -> Self {
        // Session IDs are random. Preserve the receiver's sequence within
        // each session and isolate gaps, including discarded batches.
        batches.sort_by_key(|b| (b.session, b.sequence));
        let mut result = Self::default();
        let mut last = None;
        let mut segment = 0;
        let mut status: Option<Arc<Status>> = None;
        for batch in batches {
            if last != Some((batch.session, batch.sequence)) {
                segment += 1;
                status = None;
            }
            last = Some((batch.session, batch.sequence.saturating_add(1)));
            for record in batch.records {
                match record {
                    Record::Status(s) => status = Some(Arc::new(s)),
                    Record::Voice(mut v) => {
                        v.segment = segment;
                        v.status = status
                            .as_ref()
                            .filter(|s| (0..=1500).contains(&(v.unix_ms - s.unix_ms)))
                            .cloned();
                        result.voice.push(v);
                    }
                    // Turbine emits the cadence event directly after the
                    // originating buffer, even across a gzip boundary.
                    Record::PriorityBroadcast { sample, nac, group } => {
                        if let Some(v) = result.voice.last_mut()
                            && v.segment == segment
                            && (v.sample, v.nac, v.group) == (sample, nac, group)
                        {
                            v.priority = true;
                        }
                    }
                    Record::Other => (),
                }
            }
        }
        result.voice.sort_by_key(|v| v.unix_ms);
        result
    }

    // Match the recorder's first buffer within queue jitter, then account
    // for the complete PCM duration. Pauses do not contribute audio.
    fn buffers(&self, call: &Value, tg: u32, start: i64) -> Option<Vec<usize>> {
        let mut remaining = call["length_ms"].as_i64()?;
        let mut ids = Vec::new();
        let mut prev: Option<&Voice> = None;
        let first = self
            .voice
            .partition_point(|v| v.unix_ms < start - JITTER_MS);
        for (index, v) in self.voice.iter().enumerate().skip(first) {
            // Only a detector-reported onset can divide a decoded buffer.
            let onset = if (1..v.ms).contains(&v.tone_onset_ms) {
                v.tone_onset_ms
            } else {
                0
            };
            let mut skip = 0;
            if let Some(p) = prev {
                if v.unix_ms - p.unix_ms > 2250 || p.segment != v.segment {
                    return None;
                }
            } else if v.unix_ms > start + MAX_BUFFER_MS + JITTER_MS {
                return None;
            } else {
                let begin = v.unix_ms - v.ms;
                if (begin + onset).abs_diff(start) < begin.abs_diff(start) {
                    skip = onset;
                }
                if (begin + skip).abs_diff(start) > JITTER_MS as u64 {
                    continue;
                }
            }
            if v.group != tg
                && !v
                    .status
                    .as_ref()
                    .is_some_and(|s| s.links.contains(&(v.nac, v.group, tg)))
            {
                continue;
            }
            if v.src != 0
                && call["source_ids"]
                    .as_array()
                    .is_some_and(|ids| !ids.is_empty() && !ids.iter().any(|id| id == v.src))
            {
                return None;
            }
            ids.push(index);
            if skip == 0 && remaining == onset && onset > 0 {
                return Some(ids);
            }
            remaining -= v.ms - skip;
            if remaining <= 0 {
                return (remaining == 0).then_some(ids);
            }
            prev = Some(v);
        }
        None
    }

    fn flags(&self, r: &Value, tg: u32, ids: &[usize]) -> Value {
        let flagged = |key: &str| {
            r["speakers"]
                .as_array()
                .is_some_and(|s| s.iter().any(|v| v[key] == true))
        };
        let mut flags = Value::Null;
        if flagged("priority_broadcast") {
            flags["priority_broadcast"] = json!(true);
        }
        if flagged("emergency") {
            flags["emergency_bit"] = json!(true);
        }
        for &id in ids {
            let v = &self.voice[id];
            if v.priority {
                flags["priority_broadcast"] = json!(true);
            }
            if v.emergency {
                flags["emergency_bit"] = json!(true);
            }
            if let Some(s) = &v.status {
                if s.links
                    .iter()
                    .any(|&(nac, g, _)| (nac, g) == (v.nac, v.group))
                {
                    flags["patched"] = json!(true);
                }
                if s.held
                    .iter()
                    .any(|&(g, _, left)| g == tg && left > (v.unix_ms - s.unix_ms) as u64)
                {
                    flags["air_held"] = json!(true);
                }
            }
        }
        flags
    }

    pub fn transcripts(
        &self,
        recent: &[Value],
        names: &HashMap<u32, String>,
        cutoff: DateTime<Utc>,
    ) -> Vec<Value> {
        let mut rows = Vec::<Value>::new();
        let mut seen = HashMap::<Vec<usize>, (usize, u32)>::new();
        for r in recent.iter().rev() {
            let Some(t) = r["timestamp"]
                .as_str()
                .and_then(|v| v.parse::<DateTime<Utc>>().ok())
            else {
                continue;
            };
            let Some(tg) = r["tgid"].as_u64().and_then(|v| u32::try_from(v).ok()) else {
                continue;
            };
            let Some(name) = names.get(&tg) else { continue };
            let Some(text) = r["transcription"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && t >= cutoff)
            else {
                continue;
            };
            let mut row = json!({"timestamp":t,"channel":name,"text":text});
            let ids = self
                .buffers(r, tg, t.timestamp_millis())
                .unwrap_or_default();
            let flags = self.flags(r, tg, &ids);
            if !flags.is_null() {
                row["radio"] = flags;
            }
            if !ids.is_empty() {
                // Only collapse different channels carrying every identical
                // buffer, never calls that merely share a speaker or text.
                let original = self.voice[ids[0]].group;
                let (i, prior) = *seen.entry(ids).or_insert((rows.len(), tg));
                if prior != tg {
                    if original == tg {
                        // Keep the first timestamp so near-simultaneous
                        // recordings cannot reverse the summary window.
                        rows[i]["channel"] = row["channel"].take();
                        rows[i]["text"] = row["text"].take();
                    }
                    if let Some(extra) = row["radio"].as_object() {
                        for key in extra.keys() {
                            rows[i]["radio"][key] = json!(true);
                        }
                    }
                    continue;
                }
            }
            rows.push(row);
        }
        rows
    }
}
