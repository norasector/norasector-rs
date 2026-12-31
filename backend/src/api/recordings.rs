use super::*;
use axum::extract::{Multipart, Query};
mod cache;
mod retention;
use sqlx::{Row, postgres::PgRow};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

// All cache entries use the same projection as PostgreSQL history.
// Only literal SQL can surround the projection. Request data stays in binds.
macro_rules! recording_sql {
    ($before:literal $(, $after:literal)? $(,)?) => {
        concat!(
            $before,
            "system_id,tgid,ts AT TIME ZONE 'UTC' AS timestamp,length_ms,file_url,
             coalesce(source_ids,'{}') AS source_ids,speakers,transcription,correlation_id",
            $($after)?
        )
    };
}

// Decode native columns directly. Avoid building, parsing and then re-encoding
// a JSONB document for each row in a listener's history.
#[derive(Deserialize, serde::Serialize)]
pub(super) struct Call {
    system_id: i32,
    tgid: i32,
    timestamp: DateTime<Utc>,
    length_ms: i32,
    file_url: String,
    source_ids: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    speakers: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transcription: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    correlation_id: Option<Uuid>,
}

impl sqlx::FromRow<'_, PgRow> for Call {
    fn from_row(row: &PgRow) -> std::result::Result<Self, sqlx::Error> {
        Ok(Self {
            system_id: row.try_get("system_id")?,
            tgid: row.try_get("tgid")?,
            timestamp: row.try_get("timestamp")?,
            length_ms: row.try_get("length_ms")?,
            file_url: row.try_get("file_url")?,
            source_ids: row.try_get("source_ids")?,
            speakers: row.try_get("speakers")?,
            transcription: row.try_get("transcription")?,
            correlation_id: row.try_get("correlation_id")?,
        })
    }
}

async fn channel(
    db: &PgPool,
    sys: i32,
    tg: i32,
    limit: i32,
    offset: i32,
) -> sqlx::Result<Vec<Call>> {
    sqlx::query_as(recording_sql!(
        "SELECT ",
        " FROM recordings WHERE system_id=$1 AND tgid=$2 ORDER BY ts DESC LIMIT $3 OFFSET $4"
    ))
    .bind(sys)
    .bind(tg)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
}

#[derive(Deserialize)]
struct Upload {
    system_id: i32,
    tgid: i32,
    timestamp: DateTime<Utc>,
    length_ms: i32,
    source_ids: Option<Vec<i32>>,
    speakers: Option<Vec<Value>>,
    correlation_id: Option<String>,
}
fn correlation(id: Option<&str>) -> Result<Option<Uuid>> {
    id.filter(|s| !s.is_empty())
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| BAD)
}

pub(super) async fn upload(State(s): State<App>, mut parts: Multipart) -> Result {
    let (mut meta, mut audio) = (None, None);
    while let Some(field) = parts.next_field().await.map_err(|_| BAD)? {
        match field
            .content_type()
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
        {
            "application/json" => {
                meta = Some(
                    serde_json::from_slice::<Upload>(&field.bytes().await.map_err(|_| BAD)?)
                        .map_err(|_| BAD)?,
                )
            }
            "audio/m4a" | "audio/mp4" | "audio/x-m4a" => {
                audio = Some(field.bytes().await.map_err(|_| BAD)?)
            }
            _ => {}
        }
    }
    let m = meta.ok_or(BAD)?;
    let audio = audio.filter(|a| !a.is_empty()).ok_or(BAD)?;
    if m.system_id <= 0 || m.tgid <= 0 || m.length_ms <= 0 {
        return Err(BAD);
    }
    let id = correlation(m.correlation_id.as_deref())?;
    let sources = m
        .source_ids
        .unwrap_or_default()
        .into_iter()
        .filter(|v| *v > 0)
        .collect::<Vec<_>>();
    let speakers = m
        .speakers
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item["src"].as_i64().unwrap_or(0) > 0)
        .collect::<Vec<_>>();
    let path = format!(
        "{}/{}/{}.m4a",
        m.system_id,
        m.tgid,
        m.timestamp.format("%Y%m%dT%H%M%S%.6fZ")
    );
    let url = s.storage.put(&path, &audio).await?;
    let rev = cache::version(&s, (m.system_id, m.tgid)).await;
    let saved: Call = sqlx::query_as(recording_sql!(
        "INSERT INTO recordings(system_id,tgid,ts,length_ms,file_url,source_ids,speakers,correlation_id)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(system_id,tgid,ts) DO UPDATE SET
        length_ms=excluded.length_ms,file_url=excluded.file_url,source_ids=excluded.source_ids,
        speakers=coalesce(excluded.speakers,recordings.speakers),
        correlation_id=coalesce(excluded.correlation_id,recordings.correlation_id)
        RETURNING "
    ))
    .bind(m.system_id)
    .bind(m.tgid)
    .bind(m.timestamp.naive_utc())
    .bind(m.length_ms)
    .bind(url)
    .bind(sources)
    .bind((!speakers.is_empty()).then_some(Value::Array(speakers)))
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    broadcast(&s, rev, &saved).await?;
    Ok(Json(json!({"ok":true})))
}

pub(super) fn maintain(s: App) {
    if let Some(age) = s.recording_retention {
        tokio::spawn(retention::maintain(s.clone(), age));
    }
    tokio::spawn(cache::maintain(s));
}

async fn broadcast(s: &Api, rev: Option<String>, saved: &Call) -> Result<()> {
    cache::update(s, rev, saved).await?;
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct Transcript {
    system_id: i32,
    tgid: i32,
    transcription: String,
    correlation_id: Option<String>,
    timestamp: Option<DateTime<Utc>>,
    #[serde(default)]
    src_ids: String,
}
pub(super) async fn transcribe(State(s): State<App>, Json(m): Json<Transcript>) -> Result {
    if m.system_id <= 0 || m.tgid <= 0 || m.transcription.trim().is_empty() {
        return Err(BAD);
    }
    let id = correlation(m.correlation_id.as_deref())?;
    // A transcription may beat its recording to the API. Return a retryable
    // response instead of attaching it to an unrelated call on this channel.
    let rev = cache::version(&s, (m.system_id, m.tgid)).await;
    let saved: Option<Call> = sqlx::query_as(recording_sql!(
        "UPDATE recordings SET transcription=$1 WHERE system_id=$2 AND tgid=$3 AND ts=(
           SELECT ts FROM recordings WHERE system_id=$2 AND tgid=$3 AND (
             correlation_id=$4 OR
             (($4::uuid IS NULL OR correlation_id IS NULL) AND (transcription IS NULL OR transcription=$1) AND
              (ts BETWEEN $5::timestamp-interval '5 seconds' AND $5::timestamp+interval '5 seconds'
               OR ($4 IS NULL AND $5 IS NULL))))
           ORDER BY (correlation_id=$4) DESC NULLS LAST, abs(extract(epoch from ts-$5)) ASC, ts DESC LIMIT 1 FOR UPDATE)
           RETURNING "
    ))
    .bind(&m.transcription)
    .bind(m.system_id)
    .bind(m.tgid)
    .bind(id)
    .bind(m.timestamp.map(|v| v.naive_utc()))
    .fetch_optional(&s.db)
    .await?;
    let saved = saved.ok_or(Error(StatusCode::CONFLICT))?;
    broadcast(&s, rev, &saved).await?;
    let msg = json!({"system_id":m.system_id,"tgid":m.tgid,"correlation_id":m.correlation_id.unwrap_or_default(),
        "timestamp":saved.timestamp,"transcription":m.transcription,"src_ids":m.src_ids});
    s.bus
        .write
        .clone()
        .publish::<_, _, ()>(
            format!("transcriptions:updated:{}:{}", m.system_id, m.tgid),
            msg.to_string(),
        )
        .await?;
    Ok(Json(json!({"ok":true})))
}

fn channels(path: &str) -> Option<BTreeSet<(i32, i32)>> {
    fn positive(v: &str) -> Option<i32> {
        v.chars()
            .all(|c| c.is_ascii_digit())
            .then(|| v.parse().ok())
            .flatten()
            .filter(|&n| n > 0)
    }
    let mut result = BTreeSet::new();
    let link = path.to_ascii_lowercase();
    for group in link.strip_prefix('s')?.split('s') {
        let (system, tgids) = group.split_once('c')?;
        let id = positive(system)?;
        // Older clients join channel tokens with underscores (s939c109_c111).
        for tg in tgids.replace("_c", "c").split('c') {
            result.insert((id, positive(tg)?));
        }
    }
    (result.len() <= 256).then_some(result)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct History {
    system_id: Option<i32>,
    tgids: String,
    limit: i32,
    offset: i32,
}
impl History {
    fn limit(&self, default: i32) -> i32 {
        if (1..=500).contains(&self.limit) {
            self.limit
        } else {
            default
        }
    }
}
type ChannelCalls = BTreeMap<i32, BTreeMap<i32, Vec<Call>>>;

// Limit the whole page, including a page that straddles the end of the window.
fn page_size(requested: i32, offset: i32, window: i32, full: bool) -> i32 {
    if full {
        requested
    } else {
        requested.min((window - offset).max(0))
    }
}

pub(super) async fn list(
    State(s): State<App>,
    Path(path): Path<String>,
    Query(q): Query<History>,
    h: HeaderMap,
) -> Result<Json<ChannelCalls>> {
    let admin = s.keys.admin(&h);
    let mut groups = channels(&path).ok_or(BAD)?;
    groups.retain(|&(sys, tg)| admin || s.catalog.allowed(sys as u32, tg as u32));
    let limit = q.limit(5).min(if groups.len() > 1 { 10 } else { 500 });
    let offset = q.offset.max(0);
    let limit = page_size(limit, offset, s.recent_recordings, s.keys.full_history(&h));
    if s.keys.full_history(&h) {
        Ok(Json(database_pages(&s.db, groups, limit, offset).await?))
    } else {
        Ok(Json(cache::pages(&s.bus, groups, limit, offset).await?))
    }
}

async fn database_pages(
    db: &PgPool,
    groups: BTreeSet<(i32, i32)>,
    limit: i32,
    offset: i32,
) -> Result<ChannelCalls> {
    let mut out = ChannelCalls::new();
    for &(sys, tg) in &groups {
        out.entry(sys).or_default().insert(tg, Vec::new());
    }
    if groups.is_empty() {
        return Ok(out);
    }
    let rows = if groups.len() == 1 {
        let (sys, tg) = groups.into_iter().next().ok_or(BAD)?;
        channel(db, sys, tg, limit, offset).await?
    } else {
        let (systems, tgids): (Vec<_>, Vec<_>) = groups.into_iter().unzip();
        // One bounded backwards index scan per selected channel, in one round trip.
        sqlx::query_as::<_, Call>(recording_sql!(
            "SELECT r.* FROM unnest($1::int[],$2::int[]) x(sys,tg)
         CROSS JOIN LATERAL (SELECT ",
            " FROM recordings WHERE system_id=x.sys AND tgid=x.tg
            ORDER BY ts DESC LIMIT $3 OFFSET $4) r ORDER BY x.sys,x.tg,r.timestamp DESC"
        ))
        .bind(systems)
        .bind(tgids)
        .bind(limit)
        .bind(offset)
        .fetch_all(db)
        .await?
    };
    for row in rows {
        out.entry(row.system_id)
            .or_default()
            .entry(row.tgid)
            .or_default()
            .push(row);
    }
    Ok(out)
}
pub(super) async fn recent(
    State(s): State<App>,
    Query(q): Query<History>,
    h: HeaderMap,
) -> Result<Json<Vec<Call>>> {
    if q.tgids.is_empty() {
        return Err(BAD);
    }
    let sys = q.system_id.unwrap_or(s.catalog.primary() as i32);
    let admin = s.keys.admin(&h);
    if sys <= 0 {
        return Err(BAD);
    }
    let mut ids = BTreeSet::new();
    for token in q.tgids.split(',') {
        let tg = token.parse::<i32>().ok().filter(|v| *v > 0).ok_or(BAD)?;
        if admin || s.catalog.allowed(sys as u32, tg as u32) {
            ids.insert(tg);
        }
        if ids.len() > 256 {
            return Err(BAD);
        }
    }
    let limit = page_size(
        q.limit(100),
        0,
        s.recent_recordings,
        s.keys.full_history(&h),
    );
    let ids = Vec::from_iter(ids);
    if ids.is_empty() {
        return Ok(Json(vec![]));
    }
    if !s.keys.full_history(&h) {
        return Ok(Json(cache::recent(&s.bus, sys, &ids, limit).await?));
    }
    let rows = sqlx::query_as(recording_sql!(
        "SELECT ",
        " FROM recordings WHERE system_id=$1 AND tgid=ANY($2) ORDER BY ts DESC,tgid LIMIT $3"
    ))
    .bind(sys)
    .bind(ids)
    .bind(limit)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub(super) struct Archive {
    system_id: i32,
    tgid: i32,
    since: Option<DateTime<Utc>>,
    before: Option<DateTime<Utc>>,
    limit: Option<i32>,
}

// Within one channel the timestamp is unique, so it is a stable exclusive cursor.
pub(super) async fn archive(
    State(s): State<App>,
    Query(q): Query<Archive>,
    h: HeaderMap,
) -> Result {
    let limit = q.limit.unwrap_or(100);
    if !(1..=500).contains(&limit)
        || q.system_id <= 0
        || q.tgid <= 0
        || matches!((q.since,q.before), (Some(lo),Some(hi)) if lo >= hi)
    {
        return Err(BAD);
    }
    if !s.keys.admin(&h) && !s.catalog.allowed(q.system_id as u32, q.tgid as u32) {
        return Err(MISSING);
    }
    let mut rows: Vec<Call> = sqlx::query_as(recording_sql!(
        "SELECT ",
        " FROM recordings WHERE system_id=$1 AND tgid=$2
         AND ts >= coalesce($3::timestamp, '-infinity'::timestamp)
         AND ts < coalesce($4::timestamp, 'infinity'::timestamp)
         ORDER BY ts DESC LIMIT $5"
    ))
    .bind(q.system_id)
    .bind(q.tgid)
    .bind(q.since.map(|t| t.naive_utc()))
    .bind(q.before.map(|t| t.naive_utc()))
    .bind(limit + 1)
    .fetch_all(&s.db)
    .await?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let cursor = if more {
        rows.last().map(|r| r.timestamp)
    } else {
        None
    };
    Ok(Json(
        json!({"recordings":rows,"has_more":more,"next_cursor":cursor}),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Page {
    before: Option<DateTime<Utc>>,
    limit: Option<i32>,
    system_id: Option<i32>,
    tgid: Option<i32>,
    min_length_ms: Option<i32>,
    max_length_ms: Option<i32>,
    src_id_min: Option<i32>,
    src_id_max: Option<i32>,
    single_src: bool,
    has_transcription: bool,
    diverse: bool,
}
pub(super) async fn page(State(s): State<App>, Query(q): Query<Page>) -> Result {
    let limit = q.limit.filter(|&v| v > 0).unwrap_or(50).min(200);
    let order = if q.diverse {
        "row_number() OVER (PARTITION BY system_id,tgid ORDER BY ts DESC),tgid"
    } else {
        "ts DESC,system_id,tgid"
    };
    let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(recording_sql!(
        "SELECT to_jsonb(r) FROM (SELECT ",
        " FROM recordings WHERE ts<$1
         AND ($2::int IS NULL OR system_id=$2) AND ($3::int IS NULL OR tgid=$3)
         AND ($4::int IS NULL OR length_ms>=$4) AND ($5::int IS NULL OR length_ms<=$5)
         AND ($6::int IS NULL OR source_ids[1]>=$6) AND ($7::int IS NULL OR source_ids[1]<=$7)
         AND (NOT $8 OR cardinality(source_ids)=1) AND (NOT $9 OR transcription<>'')
         ORDER BY "
    ));
    query.push(order).push(" LIMIT $10) r");
    let mut rows = query
        .build_query_scalar::<Value>()
        .bind(q.before.unwrap_or_else(Utc::now).naive_utc())
        .bind(q.system_id)
        .bind(q.tgid)
        .bind(q.min_length_ms)
        .bind(q.max_length_ms)
        .bind(q.src_id_min)
        .bind(q.src_id_max)
        .bind(q.single_src)
        .bind(q.has_transcription)
        .bind(limit + 1)
        .fetch_all(&s.db)
        .await?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let mut out = json!({"has_more":more});
    if more {
        let last = &rows[rows.len() - 1]["timestamp"];
        let time: DateTime<Utc> = serde_json::from_value(last.clone())?;
        out["next_cursor"] = json!(time);
    }
    out["recordings"] = Value::Array(rows);
    Ok(Json(out))
}
pub(super) async fn last_seen(State(s): State<App>) -> Result {
    // Look up a single timestamp per catalog channel using the primary key.
    // A page load shouldn't have to aggregate a week of recordings.
    let mut systems = Vec::new();
    let mut tgids = Vec::new();
    for system in &s.catalog.systems {
        for dept in system.departments.values() {
            for channel in &dept.channels {
                systems.push(system.id as i32);
                tgids.push(channel.tgid as i32);
            }
        }
    }
    let values = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('system_id',x.sys,'tgid',x.tg,'last_seen_ms',
           greatest(0,(extract(epoch from (now() AT TIME ZONE 'UTC'-r.ts))*1000)::bigint))
         FROM unnest($1::int[], $2::int[]) x(sys,tg)
         CROSS JOIN LATERAL (
           SELECT ts FROM recordings
           WHERE system_id=x.sys AND tgid=x.tg AND ts >= (now() AT TIME ZONE 'UTC') - interval '168 hours'
           ORDER BY ts DESC LIMIT 1
         ) r",
    )
    .bind(systems)
    .bind(tgids)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(Value::Array(values)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_limits_a_whole_page() {
        assert_eq!(page_size(500, 900, 1000, false), 100);
        assert_eq!(page_size(500, i32::MAX, 1000, false), 0);
        assert_eq!(page_size(500, 1000, 1000, true), 500);
    }
    #[test]
    fn legacy_channel_separators() {
        let expected = BTreeSet::from([(939, 109), (939, 111), (2508, 59208)]);
        assert_eq!(channels("s939c109_c111_c109s2508c59208"), Some(expected));
        for bad in ["s939c109_", "s939c10_9", "s939c109__c111", "s939c109_c"] {
            assert!(channels(bad).is_none());
        }
    }

    #[test]
    fn multi_system_links() {
        assert_eq!(channels("S939c205c205c207s2508c59208").unwrap().len(), 3);
        for bad in [
            "s0c1", "s1cs2", "c9", "s1c0", "s1s2c4", "s1c-1", "s1c1/", "s2c1c",
        ] {
            assert!(channels(bad).is_none());
        }
    }
}
