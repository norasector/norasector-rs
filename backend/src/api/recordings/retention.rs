//! Opt-in recording metadata retention. Object lifetime belongs to the bucket.
use super::{Api, App, Bus};
use chrono::{DateTime, NaiveDateTime, Utc};
use sqlx::{Either, postgres::PgAdvisoryLock};
use std::time::Duration;
use tokio::time::sleep;

const BATCH: i64 = 2000;

// Select and delete the same physical rows within one statement. Use the
// timestamp index and advance past dead tuples on a large initial catch-up.
// An inclusive lower bound keeps ties spanning two batches. Locked rows and
// late arrivals before the cursor are picked up on the next hourly pass.
const DELETE_BATCH: &str = "
    WITH removed AS (
        DELETE FROM recordings WHERE ctid = ANY(ARRAY(
            SELECT ctid FROM recordings
            WHERE ts >= coalesce($1::timestamp, '-infinity'::timestamp) AND ts < $2
            ORDER BY ts, system_id, tgid LIMIT $3 FOR UPDATE SKIP LOCKED
        )) RETURNING ts
    ) SELECT count(*), max(ts) FROM removed";

// Prune the ordered index and payload hash atomically, even for channels
// whose last row disappeared from PostgreSQL. Change the revision so a
// concurrent writer with an old snapshot retries against current data.
const TRIM: &str = r#"
local ids = redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', '(' .. ARGV[1], 'LIMIT', 0, 500)
if #ids == 0 then return 0 end
redis.call('ZREM', KEYS[1], unpack(ids))
redis.call('HDEL', KEYS[2], unpack(ids))
if redis.call('ZCARD', KEYS[1]) == 0 then
    redis.call('DEL', KEYS[2])
else
    redis.call('HSET', KEYS[2], 'rev', ARGV[2])
end
return #ids
"#;

async fn trim_cache(bus: &Bus, cutoff: DateTime<Utc>) -> anyhow::Result<i64> {
    let mut removed = 0;
    let mut conn = bus.write.clone();
    for order in bus.scan("recordings:v2:*:order").await? {
        let Some(rows) = order.strip_suffix(":order") else {
            continue;
        };
        loop {
            let n: i64 = redis::cmd("EVAL")
                .arg(TRIM)
                .arg(2)
                .arg(&order)
                .arg(rows)
                .arg(cutoff.timestamp_micros())
                .arg(uuid::Uuid::new_v4().to_string())
                .query_async(&mut conn)
                .await?;
            removed += n;
            if n < 500 {
                break;
            }
        }
    }
    Ok(removed)
}

async fn prune(s: &Api, cutoff: DateTime<Utc>) -> anyhow::Result<()> {
    // The session lock spans short, independently committed statements.
    // A second replica can serve requests without doubling the deletion rate.
    let lock = PgAdvisoryLock::new("norasector:recording-retention");
    let Either::Left(mut conn) = lock.try_acquire(s.db.acquire().await?).await? else {
        return Ok(());
    };
    let cached = trim_cache(&s.bus, cutoff).await?;
    let mut start = None;
    let mut removed = 0;
    loop {
        let (count, last): (i64, Option<NaiveDateTime>) = sqlx::query_as(DELETE_BATCH)
            .bind(start)
            .bind(cutoff.naive_utc())
            .bind(BATCH)
            .fetch_one(&mut *conn)
            .await?;
        removed += count;
        if count < BATCH {
            tracing::info!(%cutoff, removed, cached, "Recording retention complete");
            return Ok(());
        }
        start = last;
        if removed == BATCH || removed % 100_000 == 0 {
            tracing::info!(%cutoff, removed, cached, ?last, "Pruning expired recordings");
        }
        sleep(Duration::from_millis(500)).await;
    }
}

pub(super) async fn maintain(s: App, age: chrono::Duration) {
    loop {
        match prune(&s, Utc::now() - age).await {
            Ok(()) => sleep(Duration::from_secs(3600)).await,
            Err(e) => {
                tracing::warn!(%e, "Recording retention will retry in one minute");
                sleep(Duration::from_secs(60)).await;
            }
        }
    }
}
