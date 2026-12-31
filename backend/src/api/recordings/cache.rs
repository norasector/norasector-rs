//! Only ingestion and the background loader have a PostgreSQL connection.
//! Reader functions take a Redis bus so a miss cannot trigger a database query.
use super::{Api, App, Bus, Call, ChannelCalls, Error, Result, StatusCode, channel};
use redis::AsyncCommands;
use std::{collections::BTreeSet, time::Duration};

type Channel = (i32, i32);
const UNAVAILABLE: Error = Error(StatusCode::SERVICE_UNAVAILABLE);
const READY: &str = "recordings:v2:ready";

fn key((sys, tg): Channel) -> String {
    format!("recordings:v2:{sys}:{tg}")
}

const PAGE: &str = r#"
local ids = redis.call('ZREVRANGE', KEYS[1] .. ':order', ARGV[1], ARGV[2])
if #ids == 0 then return {} end
return redis.call('HMGET', KEYS[1], unpack(ids))
"#;

fn unavailable(e: redis::RedisError) -> Error {
    tracing::warn!(%e,"Recording cache unavailable");
    UNAVAILABLE
}

fn decode(row: Option<Vec<u8>>, id: Channel) -> Result<Call> {
    row.and_then(|buf| serde_json::from_slice::<Call>(&buf).ok())
        .filter(|call| (call.system_id, call.tgid) == id)
        .ok_or(UNAVAILABLE)
}

pub(super) async fn pages(
    bus: &Bus,
    groups: BTreeSet<Channel>,
    limit: i32,
    offset: i32,
) -> Result<ChannelCalls> {
    let mut out = ChannelCalls::new();
    let mut pipe = redis::pipe();
    for &id in &groups {
        out.entry(id.0).or_default().insert(id.1, vec![]);
        if limit > 0 {
            pipe.cmd("EVAL")
                .arg(PAGE)
                .arg(1)
                .arg(key(id))
                .arg(offset)
                .arg(offset + limit - 1);
        }
    }
    if !pipe.is_empty() {
        let pages: Vec<Vec<Option<Vec<u8>>>> = pipe
            .query_async(&mut bus.write.clone())
            .await
            .map_err(unavailable)?;
        for (id, rows) in groups.into_iter().zip(pages) {
            let calls = rows
                .into_iter()
                .map(|row| decode(row, id))
                .collect::<Result<Vec<_>>>()?;
            out.entry(id.0).or_default().insert(id.1, calls);
        }
    }
    Ok(out)
}

// Merge only IDs first. Fetch at most 'limit' JSON payloads across all channels.
pub(super) async fn recent(bus: &Bus, sys: i32, ids: &[i32], limit: i32) -> Result<Vec<Call>> {
    if let [tg] = ids {
        let pages = pages(bus, BTreeSet::from([(sys, *tg)]), limit, 0).await?;
        return Ok(pages
            .into_values()
            .next()
            .and_then(|v| v.into_values().next())
            .unwrap_or_default());
    }
    let mut pipe = redis::pipe();
    for &tg in ids {
        pipe.cmd("ZREVRANGE")
            .arg(format!("{}:order", key((sys, tg))))
            .arg(0)
            .arg(limit - 1);
    }
    let mut conn = bus.write.clone();
    let lists: Vec<Vec<i64>> = pipe.query_async(&mut conn).await.map_err(unavailable)?;
    let mut newest = Vec::new();
    for (&tg, times) in ids.iter().zip(lists) {
        newest.extend(times.into_iter().map(|ts| (std::cmp::Reverse(ts), tg)));
    }
    newest.sort_unstable();
    newest.truncate(limit as usize);
    if newest.is_empty() {
        return Ok(vec![]);
    }
    let mut pipe = redis::pipe();
    for &(std::cmp::Reverse(ts), tg) in &newest {
        pipe.hget(key((sys, tg)), ts);
    }
    let values: Vec<Option<Vec<u8>>> = pipe.query_async(&mut conn).await.map_err(unavailable)?;
    newest
        .into_iter()
        .zip(values)
        .filter(|(_, row)| row.is_some())
        .map(|((_, tg), row)| decode(row, (sys, tg)))
        .collect()
}

pub(super) async fn version(s: &Api, id: Channel) -> Option<String> {
    s.bus
        .write
        .clone()
        .hget::<_, _, Option<String>>(key(id), "rev")
        .await
        .map(Option::unwrap_or_default)
        .map_err(unavailable)
        .ok()
}

async fn store(
    s: &Api,
    id: Channel,
    revision: &str,
    mode: &str,
    calls: &[Call],
    publish: bool,
) -> anyhow::Result<bool> {
    let mut cmd = redis::cmd("EVAL");
    let topic = if publish {
        format!("recordings:updated:{}:{}", id.0, id.1)
    } else {
        String::new()
    };
    cmd.arg(include_str!("store_calls.lua"))
        .arg(1)
        .arg(key(id))
        .arg(mode)
        .arg(revision)
        .arg(uuid::Uuid::new_v4().to_string())
        .arg(s.recent_recordings)
        .arg(topic);
    // A late upload or an in-flight preload must not restore expired audio links.
    let cutoff = s.recording_retention.map(|age| chrono::Utc::now() - age);
    for call in calls {
        if cutoff.is_some_and(|t| call.timestamp < t) {
            continue;
        }
        cmd.arg(call.timestamp.timestamp_micros())
            .arg(serde_json::to_vec(call)?);
    }
    Ok(cmd.query_async(&mut s.bus.write.clone()).await?)
}

async fn refresh(s: &Api, id: Channel, publish: bool) -> anyhow::Result<()> {
    for _ in 0..5 {
        let rev = version(s, id)
            .await
            .ok_or_else(|| anyhow::anyhow!("cache unavailable"))?;
        let rows = channel(&s.db, id.0, id.1, s.recent_recordings, 0).await?;
        if store(s, id, &rev, "replace", &rows, publish).await? {
            return Ok(());
        }
    }
    anyhow::bail!("concurrent writes while loading channel {id:?}")
}

pub(super) async fn update(s: &Api, rev: Option<String>, call: &Call) -> anyhow::Result<()> {
    let id = (call.system_id, call.tgid);
    if let Some(rev) = rev
        && store(s, id, &rev, "update", std::slice::from_ref(call), true).await?
    {
        return Ok(());
    }
    refresh(s, id, true).await
}

// Jump between channels with the primary key. A DISTINCT over the entire
// archive would read millions of historical entries on each restart.
async fn preload(s: &Api) -> anyhow::Result<()> {
    let mut last = (0, 0);
    let mut count = 0;
    while let Some(id) = sqlx::query_as::<_, Channel>(
        "SELECT system_id,tgid FROM recordings WHERE (system_id,tgid)>($1,$2)
         ORDER BY system_id,tgid LIMIT 1",
    )
    .bind(last.0)
    .bind(last.1)
    .fetch_optional(&s.db)
    .await?
    {
        last = id;
        if s.catalog.allowed(id.0 as u32, id.1 as u32) {
            refresh(s, id, false).await?;
            count += 1;
        }
    }
    s.bus
        .write
        .clone()
        .set::<_, _, ()>(READY, s.recent_recordings)
        .await?;
    tracing::info!(channels = count, "Recording cache loaded");
    Ok(())
}

pub(super) async fn maintain(s: App) {
    let mut loaded = false;
    loop {
        let ready = s.bus.write.clone().get::<_, Option<i32>>(READY).await;
        if !loaded || !matches!(ready,Ok(Some(n)) if n==s.recent_recordings) {
            match preload(&s).await {
                Ok(()) => loaded = true,
                Err(e) => {
                    loaded = false;
                    tracing::warn!(%e,"Recording cache preload will retry");
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}
