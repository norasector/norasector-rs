use crate::{bus::Bus, config::setting};
use anyhow::{Result, ensure};
use chrono::{DateTime, NaiveDateTime, Utc};
use chrono_tz::America::Los_Angeles;
use redis::AsyncCommands;
use reqwest::Client;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

const API: &str = "https://data.seattle.gov/resource/kzjm-xkqj.json";
const WEB: &str =
    "https://web.seattle.gov/sfd/realtime911/getRecsForDatePub.asp?action=Today&incDate=&rad1=des";

#[derive(Serialize, Deserialize, Default)]
struct Incident {
    incident_id: String,
    active: bool,
    address: String,
    r#type: String,
    datetime: DateTime<Utc>,
    latitude: f64,
    longitude: f64,
    units: BTreeSet<String>,
}
fn parse(html: &str) -> Vec<Incident> {
    let doc = Html::parse_document(html);
    let rows = Selector::parse("tr[id^='row_']").unwrap();
    let cells = Selector::parse("td").unwrap();
    doc.select(&rows)
        .filter_map(|row| {
            let active = row
                .select(&cells)
                .next()?
                .value()
                .classes()
                .any(|s| s == "active");
            let fields: Vec<_> = row
                .select(&cells)
                .map(|td| td.text().collect::<String>().trim().to_string())
                .collect();
            let [ts, id, _, units, address, kind, ..] = fields.as_slice() else {
                return None;
            };
            let datetime = NaiveDateTime::parse_from_str(ts, "%m/%d/%Y %I:%M:%S %p")
                .ok()?
                .and_local_timezone(Los_Angeles)
                .earliest()?
                .to_utc();
            Some(Incident {
                incident_id: id.clone(),
                datetime,
                active,
                address: address.clone(),
                r#type: kind.clone(),
                units: units.split_whitespace().map(str::to_owned).collect(),
                ..Default::default()
            })
        })
        .collect()
}

fn coordinate(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}
pub async fn poll(http: &Client, bus: &Bus) -> Result<()> {
    let api: Vec<Value> = http
        .get(setting("SFD_API_URL", API))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let html = http
        .get(setting("SFD_WEB_URL", WEB))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let rows = parse(&html);
    ensure!(
        !rows.is_empty() || !html.contains("row_"),
        "could not parse SFD records"
    );
    let mut all = HashMap::<String, Incident>::new();
    let cached: Option<String> = bus.read.clone().get("sfd:incidents").await?;
    if let Some(payload) = cached {
        for i in serde_json::from_str::<Vec<Incident>>(&payload)? {
            all.insert(i.incident_id.clone(), i);
        }
    }
    for mut call in rows {
        let prior = all.entry(call.incident_id.clone()).or_default();
        prior.units.append(&mut call.units);
        if call.datetime >= prior.datetime {
            call.units = std::mem::take(&mut prior.units);
            call.latitude = prior.latitude;
            call.longitude = prior.longitude;
            *prior = call;
        }
    }
    let mut seen = HashMap::new();
    for entry in &api {
        let Some(id) = entry["incident_number"].as_str() else {
            continue;
        };
        let Some(call) = all.get_mut(id) else {
            continue;
        };
        let stamp = entry["datetime"].as_str().unwrap_or_default();
        if seen.get(id).is_some_and(|&previous| stamp < previous) {
            continue;
        }
        if let (Some(lat), Some(lon)) = (
            coordinate(&entry["latitude"]),
            coordinate(&entry["longitude"]),
        ) {
            call.latitude = lat;
            call.longitude = lon;
            seen.insert(id, stamp);
        }
    }
    let now = Utc::now();
    let mut out: Vec<_> = all
        .into_values()
        .filter(|i| {
            let hours = if i.active { 6 } else { 2 };
            !i.units.is_empty()
                && i.latitude != 0.
                && i.longitude != 0.
                && now - i.datetime < chrono::Duration::hours(hours)
        })
        .collect();
    out.sort_by_key(|i| i.datetime);
    bus.update("sfd:incidents", "incidents:updated", 86400, &out)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seattle_local_time_and_units() {
        let rows = parse(
            "<table><tr id='row_1'><td class='active'>1/2/2026 1:02:03 PM</td><td>F1</td><td>1</td><td>L2 E3 L2</td><td>Main</td><td>Fire</td></tr></table>",
        );
        assert_eq!(rows[0].datetime.to_rfc3339(), "2026-01-02T21:02:03+00:00");
        assert_eq!(rows[0].units.len(), 2);
        assert!(rows[0].active);
    }
}
