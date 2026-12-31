//! Decode each Redis message once. A listener that falls behind may skip old
//! audio, but never applies backpressure to another listener or to Redis.
use super::{replay::Buffer, session::Channel};
use crate::{
    bus::Bus,
    config::{Catalog, Groups, optional},
    ingester::{Activity, Frame},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use prost::Message;
use redis::AsyncCommands;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{RwLock, broadcast},
    time::{Instant, interval, sleep},
};
use uuid::Uuid;

#[derive(Clone)]
pub enum Event {
    Shutdown,
    Audio(Instant, Frame),
    Message(Option<Channel>, Arc<str>),
}
type ActivityMap = HashMap<(u32, u32), (DateTime<Utc>, u32)>;
pub struct Hub {
    pub bus: Bus,
    pub catalog: Arc<Catalog>,
    pub limit: usize,
    pub dispatch: Groups,
    pub events: broadcast::Sender<Event>,
    pub listeners: AtomicUsize,
    pub connected: AtomicUsize,
    pub subscribed: AtomicBool,
    pub activity: RwLock<Value>,
    pub replay: Mutex<Buffer>,
    systems: HashSet<u32>,
}

impl Hub {
    pub fn start(bus: Bus, catalog: Arc<Catalog>, limit: usize) -> Result<Arc<Self>> {
        let dispatch: Groups = optional("PRIORITY_DISPATCH")
            .map(|json| serde_json::from_str(&json))
            .transpose()?
            .unwrap_or_default();
        for (&system, channels) in &dispatch {
            for &tg in channels {
                anyhow::ensure!(
                    catalog.allowed(system, tg)
                        && catalog
                            .systems
                            .iter()
                            .filter(|s| s.id == system)
                            .flat_map(|s| s.departments.values())
                            .flat_map(|d| &d.channels)
                            .any(|c| c.tgid == tg && !c.encrypted),
                    "priority dispatch requires a playable catalogued channel {system}/{tg}"
                );
            }
        }
        let systems = match optional("SYSTEMIDS") {
            Some(ids) => ids
                .split(',')
                .map(|s| s.trim().parse())
                .collect::<std::result::Result<_, _>>()?,
            None => catalog.systems.iter().map(|s| s.id).collect(),
        };
        let hub = Arc::new(Self {
            bus,
            catalog,
            limit,
            dispatch,
            events: broadcast::channel(512).0,
            listeners: AtomicUsize::new(0),
            connected: AtomicUsize::new(0),
            subscribed: AtomicBool::new(false),
            activity: RwLock::new(json!({})),
            replay: Mutex::default(),
            systems,
        });
        let listener = hub.clone();
        tokio::spawn(async move {
            loop {
                let result = listener.subscribe().await;
                listener.subscribed.store(false, Ordering::Relaxed);
                if let Err(error) = result {
                    tracing::warn!(%error,"Redis subscription lost");
                }
                *listener.activity.write().await = json!({});
                *listener.replay.lock().unwrap() = Buffer::default();
                sleep(Duration::from_secs(1)).await;
            }
        });
        tokio::spawn(hub.clone().metrics());
        Ok(hub)
    }
    async fn subscribe(&self) -> Result<()> {
        let mut sub = self.bus.reader.get_async_pubsub().await?;
        sub.psubscribe(
            &[
                "sysid:*:tgid:*",
                "sysid:*:active_channel",
                "recordings:updated:*",
                "transcriptions:updated:*",
                "incidents:updated",
                "summaries:updated",
                "adsb:updated",
            ][..],
        )
        .await?;
        self.subscribed.store(true, Ordering::Relaxed);
        let mut stream = sub.on_message();
        let mut active = ActivityMap::new();
        let mut tick = interval(Duration::from_millis(100));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    self.replay.lock().unwrap().expire(Instant::now());
                    *self.activity.write().await = snapshot(&mut active, Utc::now());
                }
                message = stream.next() => {
                    let Some(message) = message else { break };
                    self.receive(&mut active, message.get_channel_name(), message.get_payload_bytes());
                }
            }
        }
        Ok(())
    }

    fn receive(&self, active: &mut ActivityMap, key: &str, payload: &[u8]) {
        if key.ends_with(":active_channel") {
            let Ok(activity) = Activity::decode(payload) else {
                return;
            };
            if !self.systems.contains(&activity.system_id) {
                return;
            }
            let ts = activity
                .ts
                .and_then(|ts| DateTime::from_timestamp(ts.seconds, ts.nanos as u32))
                .unwrap_or_else(Utc::now);
            let channel = (activity.system_id, activity.tgid);
            let entry = active.entry(channel).or_insert((ts, activity.src_id));
            if ts >= entry.0 {
                *entry = (ts, activity.src_id);
            }
        } else if key.starts_with("sysid:") {
            if let Some(frame) = Frame::validated(payload) {
                let now = Instant::now();
                if self.systems.contains(&frame.system_id) {
                    self.replay.lock().unwrap().push(&frame, now);
                }
                let _ = self.events.send(Event::Audio(now, frame));
            }
        } else if let Some(event) = update(key, payload) {
            let _ = self.events.send(event);
        }
    }

    async fn metrics(self: Arc<Self>) {
        let id = Uuid::new_v4();
        let mut tick = interval(Duration::from_millis(2500));
        let mut conn = self.bus.write.clone();
        let mut round = 0u64;
        loop {
            tick.tick().await;
            let payload =
                json!({"tuner_id":id,"active_listeners":self.connected.load(Ordering::Relaxed)});
            let mut pipe = redis::pipe();
            pipe.set_ex(format!("tuner:metrics:tuner:{id}"), payload.to_string(), 10)
                .ignore()
                .cmd("ZREMRANGEBYSCORE")
                .arg("listeners:active")
                .arg("-inf")
                .arg(Utc::now().timestamp() - 60)
                .ignore()
                .zcard("listeners:active");
            if let Ok((count,)) = pipe.query_async::<(usize,)>(&mut conn).await {
                self.listeners.store(count, Ordering::Relaxed);
            }
            if round.is_multiple_of(4)
                && let Ok(items) = conn.lrange::<_, Vec<String>>("status_updates", 0, 10).await
                && !items.is_empty()
            {
                let _ = self.events.send(Event::Message(
                    None,
                    json!({"type":"status_update","updates":items})
                        .to_string()
                        .into(),
                ));
            }
            round += 1;
        }
    }
}

fn snapshot(active: &mut ActivityMap, now: DateTime<Utc>) -> Value {
    let mut result = json!({});
    active.retain(|&(sys, tg), &mut (ts, source)| {
        let age = (now - ts).num_milliseconds();
        if !(-10000..10000).contains(&age) {
            return false;
        }
        result[sys.to_string()][tg.to_string()] = json!({
            "ts": ts, "source_id": source, "system_id": sys, "tgid": tg,
            "last_seen_ms": age.max(0)
        });
        true
    });
    result
}

fn update(key: &str, bytes: &[u8]) -> Option<Event> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let (target, msg) = match key {
        "incidents:updated" => (None, json!({"type":"incidents_updated","incidents":value})),
        "summaries:updated" => (None, json!({"type":"summary_updated","summaries":value})),
        "adsb:updated" => (None, json!({"type":"aircraft_updated","aircraft":value})),
        _ => {
            let mut parts = key.split(':');
            let kind = parts.next()?;
            if parts.next()? != "updated" {
                return None;
            }
            let channel = Channel {
                system_id: parts.next()?.parse().ok()?,
                tgid: parts.next()?.parse().ok()?,
            };
            let mut msg = match kind {
                "recordings" => json!({"type":"recordings_updated","recordings":value}),
                "transcriptions" if value.is_object() => {
                    let mut m = value;
                    m["type"] = json!("transcription_updated");
                    m
                }
                _ => return None,
            };
            msg["system_id"] = json!(channel.system_id);
            msg["tgid"] = json!(channel.tgid);
            (Some(channel), msg)
        }
    };
    Some(Event::Message(target, msg.to_string().into()))
}
