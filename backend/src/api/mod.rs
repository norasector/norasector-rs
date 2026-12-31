mod mcp;
mod patches;
mod recordings;
mod signaling;
mod storage;
mod talkers;
use crate::{
    bus::Bus,
    config::{Catalog, number, optional},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{sync::Arc, time::Duration};
use tower_http::{
    compression::CompressionLayer,
    cors::CorsLayer,
    services::{ServeDir, ServeFile},
};

type App = Arc<Api>;
type Result<T = Json<Value>> = std::result::Result<T, Error>;
struct Error(StatusCode);
const BAD: Error = Error(StatusCode::BAD_REQUEST);
const MISSING: Error = Error(StatusCode::NOT_FOUND);

impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        tracing::error!(error=?e.into(),"Request failed");
        Self(StatusCode::INTERNAL_SERVER_ERROR)
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}

struct Api {
    db: PgPool,
    bus: Bus,
    catalog: Arc<Catalog>,
    storage: storage::Storage,
    keys: Keys,
    recent_recordings: i32,
    recording_retention: Option<chrono::Duration>,
    http: reqwest::Client,
}

#[derive(Default)]
struct Keys {
    admin: Option<String>,
    read: Option<String>,
    cache: Vec<String>,
    history: Vec<String>,
    recording: Option<String>,
}
impl Keys {
    fn matches(headers: &HeaderMap, key: &Option<String>) -> bool {
        key.as_deref().is_some_and(|k| {
            !k.is_empty()
                && headers
                    .get("x-api-key")
                    .is_some_and(|h| h.as_bytes() == k.as_bytes())
        })
    }
    fn contains(h: &HeaderMap, keys: &[String]) -> bool {
        h.get("x-api-key")
            .is_some_and(|v| keys.iter().any(|k| v.as_bytes() == k.as_bytes()))
    }
    fn history_key(&self, h: &HeaderMap) -> bool {
        Self::contains(h, &self.history)
    }
    fn full_history(&self, h: &HeaderMap) -> bool {
        (self.read.is_none() && self.cache.is_empty() && self.history.is_empty())
            || self.history_key(h)
            || self.admin(h)
    }
    fn recordings(&self, h: &HeaderMap) -> bool {
        self.may_read(h) || Self::contains(h, &self.cache) || self.history_key(h)
    }
    fn admin(&self, h: &HeaderMap) -> bool {
        Self::matches(h, &self.admin)
    }
    fn may_read(&self, h: &HeaderMap) -> bool {
        (self.read.is_none() && !Self::contains(h, &self.cache) && !self.history_key(h))
            || Self::matches(h, &self.read)
            || self.admin(h)
    }
}

async fn authenticate(State(app): State<App>, req: Request, next: Next) -> Response {
    let h = req.headers();
    let allowed = match (req.method().as_str(), req.uri().path()) {
        ("POST", "/recordings" | "/api/transcriptions" | "/api/patches") => {
            Keys::matches(h, &app.keys.recording)
        }
        ("POST", "/summary") => app.keys.admin(h) || Keys::matches(h, &app.keys.recording),
        ("POST", "/sdp") | ("GET", "/api/talkers/aliases" | "/api/patches") => app.keys.may_read(h),
        ("GET", "/api/recordings/history") => app.keys.history_key(h) || app.keys.admin(h),
        ("GET", "/api/recordings/recent") => {
            app.keys.recordings(h) || Keys::matches(h, &app.keys.recording)
        }
        ("GET", path) if path.starts_with("/recordings/") => app.keys.recordings(h),
        _ => app.keys.admin(h),
    };
    if !allowed {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    // The same URL can return different records for each access level.
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, no-store"),
    );
    response
}

pub async fn run(bus: Bus, catalog: Arc<Catalog>) -> anyhow::Result<()> {
    let url = optional("POSTGRESCONNSTRING")
        .or_else(|| optional("DATABASE_URL"))
        .ok_or_else(|| anyhow::anyhow!("set DATABASE_URL"))?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&url)
        .await?;
    sqlx::query("SELECT 1 FROM recordings LIMIT 0")
        .execute(&db)
        .await?;
    let reader_keys = |name: &str| -> Vec<String> {
        optional(name)
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let keys = Keys {
        admin: optional("ADMIN_KEY"),
        read: optional("READ_KEY"),
        cache: reader_keys("CACHE_KEYS"),
        history: reader_keys("HISTORY_KEYS"),
        recording: optional("RECORDING_KEY"),
    };
    let mcp_token = optional("MCP_HEALTH_TOKEN");
    let configured: Vec<_> = [&keys.admin, &keys.read, &keys.recording, &mcp_token]
        .into_iter()
        .flatten()
        .chain(&keys.cache)
        .chain(&keys.history)
        .collect();
    anyhow::ensure!(
        configured
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            == configured.len(),
        "API keys must be distinct"
    );
    let recent_recordings = number("RECENT_RECORDINGS", 1000)?;
    anyhow::ensure!(recent_recordings > 0, "RECENT_RECORDINGS must be positive");
    let storage = storage::Storage::new()?;
    let state = Arc::new(Api {
        db,
        bus,
        catalog,
        storage,
        keys,
        recent_recordings,
        recording_retention: match number("RECORDING_RETENTION_DAYS", 0u16)? {
            0 => None,
            days => Some(chrono::Duration::days(days.into())),
        },
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()?,
    });
    recordings::maintain(state.clone());
    let mut router = Router::new()
        .route("/sdp", post(signaling::offer))
        .route(
            "/api/patches",
            get(patches::list)
                .post(patches::publish)
                .layer(DefaultBodyLimit::max(16384)),
        )
        .route(
            "/recordings",
            post(recordings::upload).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/recordings/{channels}", get(recordings::list))
        .route("/api/recordings/recent", get(recordings::recent))
        .route("/api/recordings/history", get(recordings::archive))
        .route("/api/transcriptions", post(recordings::transcribe))
        .route("/api/transcribe/recordings", get(recordings::page))
        .route(
            "/api/talkers/aliases",
            get(talkers::aliases).post(talkers::create),
        )
        .route(
            "/api/talkers/proposals",
            get(talkers::list).post(talkers::propose),
        )
        .route("/api/talkers/proposals/{id}/review", post(talkers::review))
        .route("/summary", post(submit_summary))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .route("/healthz", get(health))
        .route("/ice-servers", get(signaling::ice))
        .route("/api/region", get(region))
        .route("/systems/{ids}", get(systems))
        .route("/systems/{id}/layers", get(layers))
        .route("/systems/{id}/layers/{name}", get(layer))
        .route("/activity/last-seen", get(recordings::last_seen))
        .route("/incidents", get(incidents))
        .route("/summary", get(summary))
        .route("/api/aircraft", get(aircraft))
        .route("/api/aircraft/trails", get(trails));
    if let storage::Storage::Local(dir) = &state.storage {
        router = router.nest_service("/media", ServeDir::new(dir));
    }
    if let Some(dir) = optional("WEB_DIR") {
        router = router
            .route_service(
                "/speakerReview",
                ServeFile::new(format!("{dir}/index.html")),
            )
            .fallback_service(ServeDir::new(dir));
    }
    let router = router
        .layer(CompressionLayer::new())
        .layer(CorsLayer::permissive())
        .with_state(state.clone());
    // MCP has a separate bearer token and must not inherit browser CORS.
    let router = mcp::mount(router, &state, mcp_token)?;
    let port = number("HTTPPORT", 8090u16)?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    let _feeds = crate::workers::start_feeds(&state.bus, &state.catalog)?;
    tracing::info!(port, "HTTP ready");
    axum::serve(listener, router).await?;
    Ok(())
}

async fn health(State(s): State<App>) -> Result {
    sqlx::query("SELECT 1").execute(&s.db).await?;
    redis::cmd("PING")
        .query_async::<String>(&mut s.bus.write.clone())
        .await?;
    Ok(Json(json!({"ok":true})))
}
async fn region(State(s): State<App>) -> Json<Value> {
    Json(
        json!({"region":s.catalog.region,"systems":s.catalog.systems.iter().map(|sys|sys.id).collect::<Vec<_>>()}),
    )
}
async fn systems(State(s): State<App>, Path(ids): Path<String>) -> Result<Response> {
    let mut systems = Vec::new();
    for id in ids.split(',') {
        let id = id.parse::<u32>().map_err(|_| BAD)?;
        let sys = s
            .catalog
            .systems
            .iter()
            .find(|v| v.id == id)
            .ok_or(MISSING)?;
        if !systems.iter().any(|v: &&crate::config::System| v.id == id) {
            systems.push(sys);
        }
    }
    Ok(Json(systems).into_response())
}
async fn layers(State(s): State<App>, Path(id): Path<u32>) -> Result {
    if !s.catalog.systems.iter().any(|sys| sys.id == id) {
        return Err(MISSING);
    }
    Ok(Json(json!(
        s.catalog
            .region
            .layers
            .get(&id)
            .cloned()
            .unwrap_or_default()
    )))
}
async fn layer(State(s): State<App>, Path(key): Path<(u32, String)>) -> Result<Response> {
    let bytes = s.catalog.layers.get(&key).ok_or(MISSING)?.clone();
    Ok((
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        bytes,
    )
        .into_response())
}
async fn cached(s: &Api, key: &str) -> Result {
    let payload: Option<String> = s.bus.read.clone().get(key).await?;
    Ok(Json(serde_json::from_str(
        payload.as_deref().unwrap_or("[]"),
    )?))
}
async fn incidents(State(s): State<App>) -> Result {
    cached(&s, "sfd:incidents").await
}
async fn summary(State(s): State<App>) -> Result {
    cached(&s, "summaries:latest").await
}

#[derive(Deserialize, serde::Serialize)]
struct Summary {
    system_id: i32,
    group_name: String,
    summary: String,
    transcription_count: i32,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    #[serde(default = "Utc::now")]
    created_at: DateTime<Utc>,
}
async fn submit_summary(State(s): State<App>, Json(items): Json<Vec<Summary>>) -> Result {
    let mut tx = s.db.begin().await?;
    for item in &items {
        if item.group_name.is_empty()
            || item.group_name.chars().count() > 64
            || item.transcription_count < 0
            || item.window_end < item.window_start
        {
            return Err(BAD);
        }
        sqlx::query("INSERT INTO summaries(system_id,group_name,summary,transcription_count,window_start,window_end) VALUES ($1,$2,$3,$4,$5,$6)")
            .bind(item.system_id).bind(&item.group_name).bind(&item.summary).bind(item.transcription_count)
            .bind(item.window_start.naive_utc()).bind(item.window_end.naive_utc()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    s.bus
        .update("summaries:latest", "summaries:updated", 600, &items)
        .await?;
    Ok(Json(json!({"ok":true})))
}
async fn aircraft(State(s): State<App>) -> Result {
    Ok(Json(Value::Array(s.bus.values("adsb:aircraft:*").await?)))
}
async fn trails(State(s): State<App>) -> Result {
    let mut trails = json!({});
    let cutoff = Utc::now().timestamp_millis() - 3600000;
    let mut conn = s.bus.read.clone();
    for key in s.bus.scan("adsb:trail:*").await? {
        let members: Vec<String> = conn.zrangebyscore(&key, cutoff, "+inf").await?;
        let points: Vec<_> = members
            .iter()
            .filter_map(|m| {
                let (lat, lon) = m.split_once(',')?;
                Some(json!({"lat":lat.parse::<f64>().ok()?,"lon":lon.parse::<f64>().ok()?}))
            })
            .collect();
        if !points.is_empty() {
            trails[key.trim_start_matches("adsb:trail:")] = Value::Array(points);
        }
    }
    Ok(Json(trails))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_keys_never_grant_write_access() {
        let keys = Keys::default();
        let h = HeaderMap::new();
        assert!(keys.may_read(&h));
        assert!(!keys.admin(&h));
        assert!(!Keys::matches(&h, &keys.recording));
    }
}
