//! A channel is an ordered index of recording timestamps and a hash of JSON rows.
//! Only contiguous newest-first pages are cached. PostgreSQL owns the archive.
use super::{Api, Call, ChannelCalls};
use redis::AsyncCommands;
use std::collections::{BTreeMap, BTreeSet};

type Channel = (i32, i32);
type Versions = BTreeMap<Channel, String>;

fn key((sys, tg): Channel) -> String {
    format!("recordings:v1:{sys}:{tg}")
}

// A revision protects a slow SQL read from replacing newer calls or transcripts.
// Use the primary even when pub/sub reads come from a separate upstream feed.
pub(super) async fn version(s: &Api, id: Channel) -> Option<String> {
    match s
        .bus
        .write
        .clone()
        .hget::<_, _, Option<String>>(key(id), "rev")
        .await
    {
        Ok(rev) => Some(rev.unwrap_or_default()),
        Err(e) => {
            tracing::warn!(%e, "Recording index unavailable");
            None
        }
    }
}

const READ: &str = r#"
local rows, ids = KEYS[1], KEYS[1] .. ':order'
local rev = redis.call('HGET', rows, 'rev') or ''
local start, count = tonumber(ARGV[1]), tonumber(ARGV[2])
local page = redis.call('ZREVRANGE', ids, start, start + count - 1)
if #page < count then return {rev, {}} end
return {rev, redis.call('HMGET', rows, unpack(page))}
"#;

// Return only complete pages. A cold/expired cache or Redis error takes the
// same indexed query path as history. Pipeline all selected channels together.
pub(super) async fn read(
    s: &Api,
    groups: &mut BTreeSet<Channel>,
    out: &mut ChannelCalls,
    limit: i32,
    offset: i32,
) -> Versions {
    let mut missing = Versions::new();
    if offset > s.recent_recordings - limit {
        return missing;
    }
    let mut pipe = redis::pipe();
    for &id in groups.iter() {
        pipe.cmd("EVAL")
            .arg(READ)
            .arg(1)
            .arg(key(id))
            .arg(offset)
            .arg(limit);
    }
    type Page = (String, Vec<Option<Vec<u8>>>);
    let pages: Vec<Page> = match pipe.query_async(&mut s.bus.write.clone()).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(%e,"Reading calls from PostgreSQL");
            return missing;
        }
    };
    for (&(sys, tg), (rev, rows)) in groups.iter().zip(pages) {
        let calls: Option<Vec<Call>> = rows
            .iter()
            .map(|row| {
                serde_json::from_slice::<Call>(row.as_ref()?)
                    .ok()
                    .filter(|call| (call.system_id, call.tgid) == (sys, tg))
            })
            .collect();
        if let Some(calls) = calls.filter(|v| v.len() == limit as usize) {
            out.entry(sys).or_default().insert(tg, calls);
        } else if offset == 0 {
            missing.insert((sys, tg), rev);
        }
    }
    groups.retain(|(sys, tg)| out[sys][tg].is_empty());
    missing
}

// The timestamp is the third component of the SQL primary key. Keep its exact
// decimal representation as the member so changing a payload never duplicates it.
const STORE: &str = include_str!("store_calls.lua");

fn store(
    id: Channel,
    revision: &str,
    mode: &str,
    cap: i32,
    calls: &[Call],
) -> serde_json::Result<redis::Cmd> {
    let mut cmd = redis::cmd("EVAL");
    cmd.arg(STORE)
        .arg(1)
        .arg(key(id))
        .arg(mode)
        .arg(revision)
        .arg(uuid::Uuid::new_v4().to_string())
        .arg(cap);
    for call in calls {
        cmd.arg(call.timestamp.timestamp_micros())
            .arg(serde_json::to_vec(call)?);
    }
    Ok(cmd)
}

pub(super) async fn fill(s: &Api, versions: Versions, pages: &ChannelCalls) {
    let mut pipe = redis::pipe();
    for (id @ (sys, tg), rev) in versions {
        let calls = &pages[&sys][&tg];
        if calls.is_empty() {
            continue;
        }
        match store(id, &rev, "fill", s.recent_recordings, calls) {
            Ok(command) => {
                pipe.add_command(command).ignore();
            }
            Err(e) => tracing::warn!(%e, "Can't serialize cached calls"),
        }
    }
    if !pipe.is_empty()
        && let Err(e) = pipe.query_async::<()>(&mut s.bus.write.clone()).await
    {
        tracing::warn!(%e,"Recording cache fill failed");
    }
}

/// Returns true when Redis also published the complete live window.
pub(super) async fn update(s: &Api, revision: Option<String>, call: &Call) -> anyhow::Result<bool> {
    let mut cmd = store(
        (call.system_id, call.tgid),
        revision.as_deref().unwrap_or("invalidate"),
        "update",
        s.recent_recordings,
        std::slice::from_ref(call),
    )?;
    cmd.arg(format!(
        "recordings:updated:{}:{}",
        call.system_id, call.tgid
    ));
    Ok(cmd.query_async(&mut s.bus.write.clone()).await?)
}
