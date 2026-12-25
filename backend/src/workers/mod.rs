mod incidents;
pub mod llm;
use crate::{
    bus::Bus,
    config::{Catalog, number, optional, setting},
};
use anyhow::{Result, ensure};
use chrono::Utc;
use reqwest::Client;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

pub async fn run(mode: &str, bus: Bus, catalog: Arc<Catalog>) -> Result<()> {
    let seconds = match mode {
        "adsb" => {
            ensure!(
                !catalog.region.aircraft.is_empty(),
                "configure region.aircraft first"
            );
            // One shared lookup for all configured aircraft. Stay below the
            // anonymous 500/day allowance until an operator chooses a plan.
            number("POLL_INTERVAL", 180u64)?
        }
        "scraper" => {
            ensure!(
                setting("SCRAPER_TYPE", "sfd") == "sfd",
                "unsupported SCRAPER_TYPE"
            );
            number("POLL_INTERVAL", 60)?
        }
        "stats" => number("POLL_INTERVAL", 2)?,
        _ => unreachable!(),
    };
    let mut client = Client::builder().timeout(Duration::from_secs(15));
    if mode == "adsb" {
        // A custom X-Api-Key header must stay on the configured API origin.
        client = client.redirect(reqwest::redirect::Policy::none());
    }
    let http = client.build()?;
    loop {
        let mut delay = Duration::from_secs(seconds);
        let cycle = match mode {
            "adsb" => aircraft(&http, &bus, &catalog, &mut delay).await,
            "scraper" => incidents::poll(&http, &bus).await,
            _ => stats(&http, &bus).await,
        };
        if seconds == 0 {
            return cycle;
        }
        if let Err(error) = cycle {
            tracing::warn!(%error,mode,retry_seconds=delay.as_secs(),"Poll failed");
        }
        tokio::time::sleep(delay).await;
    }
}

fn retry_delay(header: Option<&str>) -> Duration {
    let seconds = header.and_then(|text| {
        text.parse::<u64>().ok().or_else(|| {
            let date = chrono::DateTime::parse_from_rfc2822(text).ok()?;
            (date.timestamp() - Utc::now().timestamp()).try_into().ok()
        })
    });
    Duration::from_secs(seconds.unwrap_or(900))
}

async fn aircraft(http: &Client, bus: &Bus, catalog: &Catalog, delay: &mut Duration) -> Result<()> {
    let config = &catalog.region.aircraft;
    let ids = config.keys().cloned().collect::<Vec<_>>().join(",");
    let base = setting("BASE_URL", "https://api.adsb.lol/v2");
    let mut req = http.get(format!("{}/icao/{ids}", base.trim_end_matches('/')));
    if let Some(key) = optional("ADSB_API_KEY") {
        req = req.header("X-Api-Key", key);
    }
    let response = req.send().await?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let retry = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok());
        *delay = (*delay).max(retry_delay(retry));
    }
    let response: Value = response.error_for_status()?.json().await?;
    let now = Utc::now().timestamp_millis();
    let mut updates = vec![];
    let mut pipe = redis::pipe();
    for a in response["ac"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing aircraft array"))?
    {
        let hex = a["hex"].as_str().unwrap_or_default().to_ascii_uppercase();
        let Some(info) = config.get(&hex) else {
            continue;
        };
        let (Some(lat), Some(lon)) = (a["lat"].as_f64(), a["lon"].as_f64()) else {
            continue;
        };
        if (lat == 0. && lon == 0.) || lat.abs() > 90. || lon.abs() > 180. {
            continue;
        }
        let ac = json!({"hex":hex,"label":info.label,"type":info.r#type,"lat":lat,"lon":lon,
            "callsign":a["flight"].as_str().unwrap_or_default().trim(),"alt_baro":a["alt_baro"].as_i64().unwrap_or(0),
            "gs":a["gs"].as_f64().unwrap_or_default(),"track":a["track"].as_f64().unwrap_or_default(),
            "squawk":a["squawk"].as_str().unwrap_or_default(),"category":a["category"].as_str().unwrap_or_default(),"updated_at":now});
        let trail = format!("adsb:trail:{hex}");
        pipe.set_ex(format!("adsb:aircraft:{hex}"), ac.to_string(), 60)
            .ignore()
            .zadd(&trail, format!("{lat:.6},{lon:.6}"), now)
            .ignore()
            .cmd("ZREMRANGEBYSCORE")
            .arg(&trail)
            .arg("-inf")
            .arg(now - 3600000)
            .ignore()
            .cmd("ZREMRANGEBYRANK")
            .arg(&trail)
            .arg(0)
            .arg(-201)
            .ignore()
            .expire(trail, 3600)
            .ignore();
        updates.push(ac);
    }
    pipe.publish("adsb:updated", serde_json::to_vec(&updates)?)
        .ignore()
        .query_async::<()>(&mut bus.write.clone())
        .await?;
    Ok(())
}

async fn stats(http: &Client, bus: &Bus) -> Result<()> {
    let rows = bus.values("tuner:metrics:tuner:*").await?;
    let count: u64 = rows
        .iter()
        .filter_map(|v| v["active_listeners"].as_u64())
        .sum();
    let base = setting("INFLUXDBHOST", "http://localhost:8086");
    let mut req = http.post(format!("{base}/api/v2/write")).query(&[
        ("org", setting("INFLUXDBORG", "norasector")),
        ("bucket", setting("INFLUXDBBUCKET", "receiver")),
    ]);
    if let Some(token) = optional("INFLUXDBAUTHTOKEN") {
        req = req.header("authorization", format!("Token {token}"));
    }
    req.body(format!("tuner.listener_count listener_count={count}i"))
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adsb_retry_after() {
        assert_eq!(retry_delay(Some("3600")), Duration::from_secs(3600));
        assert_eq!(retry_delay(None), Duration::from_secs(900));
        assert_eq!(retry_delay(Some("invalid")), Duration::from_secs(900));
        let next = (Utc::now() + chrono::Duration::minutes(10))
            .format("%a, %d %b %Y %T GMT")
            .to_string();
        assert!((598..=600).contains(&retry_delay(Some(&next)).as_secs()));
    }
}
