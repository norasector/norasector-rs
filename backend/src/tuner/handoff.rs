//! During a Fly deployment both tuners subscribe to audio, but only the owner
//! of the SDP queue can start sessions. The API keeps queuing during cutover.
use super::hub::Hub;
use crate::bus::Bus;
use anyhow::Result;
use axum::{Router, http::StatusCode, routing::get};
use redis::AsyncCommands;
use std::sync::{Arc, atomic::Ordering};
use tokio::{
    net::TcpListener,
    sync::watch,
    time::{Duration, Instant, sleep, timeout},
};
use uuid::Uuid;

// Ownership and removal must be atomic even if a suspended process resumes
// after its lease expired. A crash leaves a shorter gap than the API's 15s wait.
const TAKE: &str = r#"
local owner = redis.call('GET', KEYS[2])
if owner and owner ~= ARGV[1] then
    if string.match(owner, '^%d+:') == string.match(ARGV[1], '^%d+:') then
        return redis.error_reply('The running tuner already uses this UDP port')
    end
    return false
end
if not owner or redis.call('PTTL', KEYS[2]) < 2000 then
    redis.call('SET', KEYS[2], ARGV[1], 'EX', 3)
end
if ARGV[2] == '1' then return redis.call('LPOP', KEYS[1]) end
return false
"#;

pub struct Handoff {
    owner: String,
    key: String,
    legacy: Vec<String>,
    pub heartbeat: watch::Sender<Option<Instant>>,
}

impl Handoff {
    pub async fn new(bus: &Bus, topic: &str, port: u16) -> Result<Self> {
        let key = format!("{topic}:owner");
        // Snapshot before starting our own reporter. A pre-handoff tuner
        // only has the existing ten-second metrics heartbeat, not a lease.
        let legacy = if bus.write.clone().exists(&key).await? {
            Vec::new()
        } else {
            bus.scan("tuner:metrics:tuner:*").await?
        };
        Ok(Self {
            owner: format!("{port}:{}", Uuid::new_v4()),
            heartbeat: watch::Sender::new(None),
            key,
            legacy,
        })
    }

    pub async fn next(
        &mut self,
        conn: &mut redis::aio::MultiplexedConnection,
        topic: &str,
        available: bool,
    ) -> redis::RedisResult<Option<String>> {
        if !self.legacy.is_empty() {
            if conn.exists::<_, bool>(&self.legacy).await? {
                self.heartbeat.send_replace(Some(Instant::now()));
                sleep(Duration::from_millis(200)).await;
                return Ok(None);
            }
            self.legacy.clear();
        }
        let payload = redis::cmd("EVAL")
            .arg(TAKE)
            .arg(2)
            .arg(topic)
            .arg(&self.key)
            .arg(&self.owner)
            .arg(available)
            .query_async::<Option<String>>(conn)
            .await?;
        self.heartbeat.send_replace(Some(Instant::now()));
        if payload.is_none() {
            sleep(Duration::from_millis(100)).await;
        }
        Ok(payload)
    }

    pub async fn release(&self, bus: &Bus) {
        let release = redis::cmd("EVAL")
            .arg(
                "if redis.call('GET',KEYS[1]) == ARGV[1] then return redis.call('DEL',KEYS[1]) end",
            )
            .arg(1)
            .arg(&self.key)
            .arg(&self.owner)
            .to_owned();
        let mut conn = bus.write.clone();
        let _ = timeout(
            Duration::from_millis(500),
            release.query_async::<()>(&mut conn),
        )
        .await;
    }
}

// Private Machine check. A standby can be healthy without taking any calls.
pub async fn health(
    hub: Arc<Hub>,
    heartbeat: watch::Receiver<Option<Instant>>,
    port: u16,
) -> Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    let route = Router::new().route(
        "/healthz",
        get(move || async move {
            if hub.subscribed.load(Ordering::Relaxed)
                && heartbeat
                    .borrow()
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
            {
                StatusCode::OK
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            }
        }),
    );
    axum::serve(listener, route).await?;
    Ok(())
}
