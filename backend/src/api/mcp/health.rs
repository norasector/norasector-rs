//! The only probes exposed to MCP. No user-supplied query, key or destination.
use super::super::Bus;
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::{Duration, Instant};
use tokio::{sync::Mutex, time::timeout};

const LIMIT: Duration = Duration::from_secs(2);
const CACHE: Duration = Duration::from_secs(2);
pub(super) const SCOPE: &str =
    "PostgreSQL, Redis and reporting tuners only. No RF, audio or host utilization checks.";

pub(super) struct Monitor {
    pub db: PgPool,
    pub bus: Bus,
    pub recent: Mutex<Option<(Instant, Value)>>,
}

impl Monitor {
    pub async fn report(&self) -> Value {
        // Concurrent tool calls share one set of probes on each API replica.
        let mut recent = self.recent.lock().await;
        if let Some((at, report)) = recent.as_ref()
            && at.elapsed() < CACHE
        {
            return report.clone();
        }
        let (db, redis, tuners) = tokio::join!(
            probe(async { sqlx::query("SELECT 1").execute(&self.db).await.is_ok() }),
            probe(async {
                redis::cmd("PING")
                    .query_async::<String>(&mut self.bus.write.clone())
                    .await
                    .is_ok_and(|reply| reply == "PONG")
            }),
            timeout(LIMIT, tuner_counts(&self.bus))
        );
        let report = summarize(db, redis, tuners.ok().and_then(Result::ok));
        *recent = Some((Instant::now(), report.clone()));
        report
    }
}

async fn probe(check: impl Future<Output = bool>) -> Option<u64> {
    let start = Instant::now();
    timeout(LIMIT, check)
        .await
        .unwrap_or(false)
        .then(|| start.elapsed().as_millis() as u64)
}

async fn tuner_counts(bus: &Bus) -> anyhow::Result<(usize, u64)> {
    // Hub::metrics refreshes each heartbeat every 2.5s with a 10s expiry.
    let keys = bus.scan("tuner:metrics:tuner:*").await?;
    anyhow::ensure!(!keys.is_empty() && keys.len() <= 128);
    let mut conn = bus.read.clone();
    let mut pipe = redis::pipe();
    for key in &keys {
        pipe.pttl(key);
    }
    let ttls: Vec<i64> = pipe.query_async(&mut conn).await?;
    let rows: Vec<Option<String>> = redis::cmd("MGET").arg(&keys).query_async(&mut conn).await?;
    counts(&ttls, &rows)
}

fn counts(ttls: &[i64], rows: &[Option<String>]) -> anyhow::Result<(usize, u64)> {
    anyhow::ensure!(ttls.len() == rows.len() && !rows.is_empty());
    let mut listeners = 0u64;
    for (ttl, raw) in ttls.iter().zip(rows) {
        anyhow::ensure!((1..=10_000).contains(ttl));
        let row: Value = serde_json::from_str(raw.as_deref().unwrap_or_default())?;
        let n = row["active_listeners"]
            .as_u64()
            .ok_or_else(|| anyhow::anyhow!("invalid count"))?;
        listeners = listeners
            .checked_add(n)
            .ok_or_else(|| anyhow::anyhow!("count overflow"))?;
    }
    Ok((rows.len(), listeners))
}

fn summarize(db: Option<u64>, redis: Option<u64>, tuners: Option<(usize, u64)>) -> Value {
    let mut alerts = vec![];
    let mut services = json!({});
    for (name, latency) in [("postgres", db), ("redis", redis)] {
        services[name] = json!({"up":latency.is_some(),"latency_ms":latency});
        let (severity, reason) = match latency {
            None => ("critical", "Probe failed or timed out"),
            Some(1500..) => ("critical", "Latency reached 1500 ms"),
            Some(500..) => ("warning", "Latency reached 500 ms"),
            _ => continue,
        };
        alerts.push(json!({"severity":severity,"signal":name,"reason":reason}));
    }
    if let Some((n, listeners)) = tuners {
        services["tuner"] = json!({"reporting_tuners":n,"active_listeners":listeners});
    } else {
        services["tuner"] = Value::Null;
        alerts.push(json!({"severity":"critical","signal":"tuner","reason":"No verified fresh tuner metrics"}));
    }
    alerts.sort_by_key(|entry| entry["severity"] != "critical");
    let status = if db.is_none_or(|ms| ms >= 1500) || redis.is_none_or(|ms| ms >= 1500) {
        "critical"
    } else if tuners.is_none() {
        "unknown"
    } else if alerts.is_empty() {
        "healthy"
    } else {
        "warning"
    };
    json!({"system":"NoraSector","source":"api_probes","scope":SCOPE,"observed_at":Utc::now(),
        "status":status, "services":services, "alerts":alerts})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_are_scoped_and_sorted() {
        let r = summarize(Some(499), Some(2), Some((1, 0)));
        assert_eq!(r["status"], "healthy");
        assert_eq!(r["services"]["tuner"]["active_listeners"], 0);
        assert_eq!(
            summarize(Some(500), Some(10), Some((1, 1)))["status"],
            "warning"
        );
        let r = summarize(Some(500), None, None);
        assert_eq!(r["status"], "critical");
        assert_eq!(r["alerts"][0]["signal"], "redis");
        assert_eq!(r["alerts"][2]["severity"], "warning");
        assert_eq!(summarize(Some(1500), Some(1), None)["status"], "critical");
        let r = summarize(Some(20), Some(20), None);
        assert_eq!(r["status"], "unknown");
        assert!(r["services"]["tuner"].is_null());
        assert_eq!(r["alerts"][0]["severity"], "critical");
    }

    #[test]
    fn missing_or_stale_data_never_becomes_zero_listeners() {
        let row = Some(json!({"active_listeners":7, "tuner_id":"private"}).to_string());
        assert_eq!(
            counts(&[1, 10000], &[row.clone(), row.clone()]).unwrap(),
            (2, 14)
        );
        for ttl in [-2, -1, 0, 10001] {
            assert!(counts(&[ttl], std::slice::from_ref(&row)).is_err());
        }
        assert!(counts(&[], &[]).is_err());
        for invalid in [None, Some("{}".into()), Some("invalid".into())] {
            assert!(counts(&[100], &[invalid]).is_err());
        }
    }
}
