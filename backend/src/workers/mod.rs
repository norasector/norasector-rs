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

fn client(mode: &str, catalog: &Catalog) -> Result<Client> {
    let mut client = Client::builder().timeout(Duration::from_secs(15));
    match mode {
        "adsb" => {
            ensure!(
                !catalog.region.aircraft.is_empty(),
                "configure region.aircraft first"
            );
            // Never forward the custom X-Api-Key to a redirect target.
            client = client.redirect(reqwest::redirect::Policy::none());
        }
        "scraper" => ensure!(
            setting("SCRAPER_TYPE", "sfd") == "sfd",
            "unsupported SCRAPER_TYPE"
        ),
        "stats" => (),
        _ => anyhow::bail!("unknown worker {mode}"),
    }
    Ok(client.build()?)
}

async fn poll(
    mode: &str,
    http: &Client,
    bus: &Bus,
    catalog: &Catalog,
    delay: &mut Duration,
) -> Result<()> {
    match mode {
        "adsb" => aircraft(http, bus, catalog, delay).await,
        "scraper" => incidents::poll(http, bus).await,
        "stats" => stats(http, bus).await,
        _ => unreachable!(),
    }
}

pub async fn run(mode: &str, bus: Bus, catalog: Arc<Catalog>) -> Result<()> {
    let http = client(mode, &catalog)?;
    let default = match mode {
        "adsb" => 180, // 480 requests per day without a feeder key.
        "scraper" => 60,
        _ => 2,
    };
    let seconds = number("POLL_INTERVAL", default)?;
    loop {
        let mut delay = Duration::from_secs(seconds);
        let cycle = poll(mode, &http, &bus, &catalog, &mut delay).await;
        if seconds == 0 {
            return cycle;
        }
        if let Err(error) = cycle {
            tracing::warn!(%error,mode,retry_seconds=delay.as_secs(),"Poll failed");
        }
        tokio::time::sleep(delay).await;
    }
}

// API replicas share one schedule per feed. Reserve enough time for both
// 15-second SFD requests. A crashed replica leaves only an expiring lease.
const CLAIM: &str = r#"
if redis.call("SET", KEYS[1], ARGV[1], "NX", "EX", ARGV[2]) then return 0 end
return math.max(1, redis.call("PTTL", KEYS[1]))
"#;

// Start the next interval at completion. A provider's Retry-After must
// survive a rolling deployment, but a late response cannot change a new lease.
const RESCHEDULE: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
    return redis.call("EXPIRE", KEYS[1], ARGV[2])
end
return 0
"#;

async fn shared_poll(
    mode: &str,
    seconds: u64,
    http: &Client,
    bus: &Bus,
    catalog: &Catalog,
) -> Result<Duration> {
    let key = format!("feeds:{mode}:schedule");
    let token = uuid::Uuid::new_v4().to_string();
    let mut conn = bus.write.clone();
    let wait: u64 = redis::cmd("EVAL")
        .arg(CLAIM)
        .arg(1)
        .arg(&key)
        .arg(&token)
        .arg(seconds.max(45))
        .query_async(&mut conn)
        .await?;
    if wait != 0 {
        return Ok(Duration::from_millis(wait).min(Duration::from_secs(seconds)));
    }
    let mut delay = Duration::from_secs(seconds);
    let result = poll(mode, http, bus, catalog, &mut delay).await;
    let renewed: bool = redis::cmd("EVAL")
        .arg(RESCHEDULE)
        .arg(1)
        .arg(&key)
        .arg(&token)
        .arg(delay.as_secs())
        .query_async(&mut conn)
        .await?;
    ensure!(renewed, "feed lease expired");
    match result {
        Ok(()) => tracing::info!(mode, "Feed published"),
        Err(error) => tracing::warn!(%error, mode, retry_seconds=delay.as_secs(), "Poll failed"),
    }
    Ok(delay)
}

pub fn start_feeds(bus: &Bus, catalog: &Arc<Catalog>) -> Result<tokio::task::JoinSet<()>> {
    let mut jobs = tokio::task::JoinSet::new();
    for (mode, setting) in [
        ("adsb", "API_ADSB_INTERVAL"),
        ("scraper", "API_SFD_INTERVAL"),
    ] {
        let seconds = number(setting, 0u64)?;
        if seconds == 0 {
            continue;
        }
        let http = client(mode, catalog)?;
        let bus = bus.clone();
        let catalog = catalog.clone();
        jobs.spawn(async move {
            loop {
                let delay = shared_poll(mode, seconds, &http, &bus, &catalog)
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error,mode,"Cannot schedule feed");
                        Duration::from_secs(5)
                    });
                tokio::time::sleep(delay).await;
            }
        });
    }
    Ok(jobs)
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
