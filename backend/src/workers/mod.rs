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
            number("POLL_INTERVAL", 3u64)?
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
    let http = Client::builder().timeout(Duration::from_secs(15)).build()?;
    loop {
        let cycle = match mode {
            "adsb" => aircraft(&http, &bus, &catalog).await,
            "scraper" => incidents::poll(&http, &bus).await,
            _ => stats(&http, &bus).await,
        };
        if seconds == 0 {
            return cycle;
        }
        if let Err(error) = cycle {
            tracing::warn!(%error,mode,"Poll failed");
        }
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    }
}

async fn aircraft(http: &Client, bus: &Bus, catalog: &Catalog) -> Result<()> {
    let config = &catalog.region.aircraft;
    let ids = config.keys().cloned().collect::<Vec<_>>().join(",");
    let base = setting("BASE_URL", "https://api.adsb.lol/v2");
    let response: Value = http
        .get(format!("{base}/icao/{ids}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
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
