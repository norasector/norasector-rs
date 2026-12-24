use super::hub::{Event, Hub};
use crate::config::{Catalog, Groups};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{
    sync::{broadcast::error::RecvError, mpsc, watch},
    time::{Instant, interval, sleep_until, timeout},
};
use uuid::Uuid;
use webrtc::{
    api::media_engine::MIME_TYPE_OPUS,
    data_channel::{RTCDataChannel, data_channel_state::RTCDataChannelState},
    media::Sample,
    peer_connection::{
        RTCPeerConnection, peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
    rtp_transceiver::rtp_codec::RTCRtpCodecCapability,
    track::track_local::track_local_static_sample::TrackLocalStaticSample,
};

const HOLD: Duration = Duration::from_millis(300);

type Control = Arc<RTCDataChannel>;
type Command = (Tune, Option<Control>);
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Channel {
    pub system_id: u32,
    pub tgid: u32,
}
#[derive(Deserialize)]
struct Tune {
    r#type: String,
    tgids: Groups,
    priority: Option<Channel>,
}
#[derive(Default)]
struct Dial {
    tuned: Groups,
    priority: Channel,
    live: Channel,
    source: u32,
}
impl Dial {
    fn contains(&self, c: Channel) -> bool {
        self.tuned
            .get(&c.system_id)
            .is_some_and(|list| list.contains(&c.tgid))
    }
    fn accepts(&self, c: Channel) -> bool {
        self.contains(c) && (self.live.tgid == 0 || self.live == c || self.priority == c)
    }
    fn clear(&mut self) {
        self.live = Channel::default();
        self.source = 0;
    }
    fn tune(&mut self, mut req: Tune, catalog: &Catalog, admin: bool, limit: usize) -> Vec<Value> {
        let mut updates = Vec::new();
        req.tgids.retain(|&sys, list| {
            let mut seen = std::collections::HashSet::new();
            list.retain(|&tg| {
                if !seen.insert(tg) {
                    return false;
                }
                if !admin && !catalog.allowed(sys, tg) {
                    updates.push(json!({"type":"channel_restricted","system_id":sys,"tgid":tg}));
                    return false;
                }
                true
            });
            !list.is_empty()
        });
        if !admin && req.tgids.values().map(Vec::len).sum::<usize>() > limit {
            updates.push(json!({"type":"too_many_channels","limit":limit}));
        } else {
            self.tuned = req.tgids;
            self.priority = req
                .priority
                .filter(|&c| self.contains(c))
                .unwrap_or_default();
            if !self.contains(self.live) {
                self.clear();
            }
        }
        updates.push(json!({"type":"channels_tuned","tgids":self.tuned,"priority":self.priority}));
        updates
    }
    fn identity(&self) -> Value {
        json!({"type":"now_playing","active_tgid":self.live.tgid,"active_system_id":self.live.system_id,"active_source_id":self.source})
    }
}

pub struct Peer {
    track: Arc<TrackLocalStaticSample>,
    control: Control,
    commands: mpsc::Receiver<Command>,
    closed: watch::Receiver<bool>,
}
fn bind(dc: &Control, tx: mpsc::Sender<Command>, close: watch::Sender<bool>) {
    let weak = Arc::downgrade(dc);
    let separate = dc.label() == "tune-and-now-playing";
    dc.on_message(Box::new(move |msg| {
        if msg.data.len() <= 16384
            && let Ok(tune) = serde_json::from_slice::<Tune>(&msg.data)
            && tune.r#type == "tune_tgids"
        {
            let _ = tx.try_send((tune, if separate { weak.upgrade() } else { None }));
        }
        Box::pin(async {})
    }));
    dc.on_close(Box::new(move || {
        let _ = close.send(true);
        Box::pin(async {})
    }));
}
pub async fn negotiate(
    pc: &RTCPeerConnection,
    offer: RTCSessionDescription,
) -> Result<(RTCSessionDescription, Peer)> {
    let (tx, commands) = mpsc::channel(16);
    let (end, closed) = watch::channel(false);
    let close = end.clone();
    pc.on_peer_connection_state_change(Box::new(move |state| {
        if matches!(
            state,
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
        ) {
            let _ = close.send(true);
        }
        Box::pin(async {})
    }));
    let control = pc.create_data_channel("activity", None).await?;
    bind(&control, tx.clone(), end.clone());
    pc.on_data_channel(Box::new(move |dc| {
        bind(&dc, tx.clone(), end.clone());
        Box::pin(async {})
    }));
    // Opus RTP always uses a 48 kHz clock, independent of receiver sample rate.
    let codec = RTCRtpCodecCapability {
        mime_type: MIME_TYPE_OPUS.into(),
        clock_rate: 48000,
        channels: 2,
        ..Default::default()
    };
    let track = Arc::new(TrackLocalStaticSample::new(
        codec,
        "audio".into(),
        "norasector".into(),
    ));
    let sender = pc.add_track(track.clone()).await?;
    tokio::spawn(async move { while sender.read_rtcp().await.is_ok() {} });
    pc.set_remote_description(offer).await?;
    let answer = pc.create_answer(None).await?;
    let mut gathered = pc.gathering_complete_promise().await;
    pc.set_local_description(answer).await?;
    gathered.recv().await;
    Ok((
        pc.local_description().await.context("missing answer")?,
        Peer {
            track,
            control,
            commands,
            closed,
        },
    ))
}
async fn send(channel: &Control, msg: String) -> Result<()> {
    ensure!(
        channel.buffered_amount().await < 1024 * 1024,
        "slow data channel"
    );
    timeout(Duration::from_secs(2), channel.send_text(msg)).await??;
    Ok(())
}
impl Peer {
    pub async fn listen(mut self, hub: Arc<Hub>, admin: bool) -> Result<()> {
        let (ready, wait) = tokio::sync::oneshot::channel();
        self.control.on_open(Box::new(move || {
            let _ = ready.send(());
            Box::pin(async {})
        }));
        if self.control.ready_state() != RTCDataChannelState::Open {
            tokio::select! {
                _ = self.closed.changed() => return Ok(()),
                opened = timeout(Duration::from_secs(20), wait) => opened??,
            }
        }
        let id = Uuid::new_v4().to_string();
        hub.connected.fetch_add(1, Ordering::Relaxed);
        let result = self.play(&hub, admin, &id).await;
        hub.connected.fetch_sub(1, Ordering::Relaxed);
        let _ = hub
            .bus
            .write
            .clone()
            .zrem::<_, _, ()>("listeners:active", id)
            .await;
        result
    }
    async fn report(&self, hub: &Hub, dial: &Dial, reply: &Option<Control>) -> Result<()> {
        let mut msg = dial.identity();
        if let Some(dc) = reply {
            send(dc, msg.to_string()).await?;
        }
        msg["type"] = json!("activity");
        msg["activity"] = hub.activity.read().await.clone();
        msg["total_listeners"] = json!(hub.listeners.load(Ordering::Relaxed));
        send(&self.control, msg.to_string()).await
    }
    async fn play(&mut self, hub: &Hub, admin: bool, id: &str) -> Result<()> {
        let mut dial = Dial::default();
        let mut reply = None;
        let mut events = hub.events.subscribe();
        let mut tick = interval(Duration::from_millis(500));
        let mut heartbeat = interval(Duration::from_secs(30));
        let mut until = Instant::now();
        loop {
            tokio::select! {
                _ = self.closed.changed() => break,
                _ = heartbeat.tick() => {
                    let mut redis = hub.bus.write.clone();
                    let _: redis::RedisResult<()> = redis
                        .zadd("listeners:active", id, Utc::now().timestamp())
                        .await;
                }
                _ = tick.tick() => self.report(hub, &dial, &reply).await?,
                _ = sleep_until(until), if dial.live.tgid != 0 => {
                    dial.clear();
                    self.report(hub, &dial, &reply).await?;
                }
                command = self.commands.recv() => {
                    let Some((request, channel)) = command else { break };
                    reply = channel;
                    for update in dial.tune(request, &hub.catalog, admin, hub.limit) {
                        send(&self.control, update.to_string()).await?;
                    }
                    self.report(hub, &dial, &reply).await?;
                }
                event = events.recv() => match event {
                    Err(RecvError::Closed) => break,
                    Err(RecvError::Lagged(_)) => {
                        events = hub.events.subscribe();
                        dial.clear();
                        self.report(hub, &dial, &reply).await?;
                    }
                    Ok(Event::Message(target, message)) => {
                        if target.is_none_or(|channel| dial.contains(channel)) {
                            send(&self.control, message.to_string()).await?;
                        }
                    }
                    Ok(Event::Audio(received, frame)) => {
                        let next = Channel { system_id: frame.system_id, tgid: frame.tgid };
                        if received.elapsed() > HOLD || !dial.accepts(next) {
                            continue;
                        }

                        let micros = match frame.sample_length_microseconds {
                            0 => 40_000,
                            duration => duration,
                        };
                        self.track.write_sample(&Sample {
                            data: frame.data,
                            duration: Duration::from_micros(micros.into()),
                            ..Default::default()
                        }).await?;
                        until = Instant::now() + HOLD;
                        if dial.live != next || dial.source != frame.src_id {
                            dial.live = next;
                            dial.source = frame.src_id;
                            self.report(hub, &dial, &reply).await?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_restrictions_and_rejected_tunes() {
        let catalog = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/example"),
        )
        .unwrap();
        let mut dial = Dial::default();
        let tune = |list| Tune {
            r#type: "tune_tgids".into(),
            tgids: Groups::from([(42, list)]),
            priority: Some(Channel {
                system_id: 42,
                tgid: 104,
            }),
        };
        let messages = dial.tune(tune(vec![101, 102]), &catalog, false, 1);
        assert_eq!(messages[0]["type"], "too_many_channels");
        assert_eq!(messages[1]["tgids"], json!({}));
        let messages = dial.tune(tune(vec![101, 101, 104]), &catalog, false, 1);
        assert_eq!(messages[0]["type"], "channel_restricted");
        assert_eq!(messages[1]["tgids"], json!({"42":[101]}));
        assert_eq!(dial.priority, Channel::default());
        let messages = dial.tune(tune(vec![101, 102]), &catalog, false, 1);
        assert_eq!(messages[1]["tgids"], json!({"42":[101]}));
    }
    #[test]
    fn transmission_handoff() {
        let north = Channel {
            system_id: 939,
            tgid: 205,
        };
        let east = Channel {
            system_id: 939,
            tgid: 209,
        };
        let other = Channel {
            system_id: 940,
            tgid: 205,
        };
        let mut d = Dial {
            tuned: Groups::from([(939, vec![205, 209]), (940, vec![205])]),
            priority: east,
            live: north,
            source: 77,
        };
        assert!(d.accepts(north) && d.accepts(east) && !d.accepts(other));
        d.clear();
        assert!(d.accepts(other));
        assert_eq!(d.identity()["active_source_id"], 0);
        d.tuned.remove(&939);
        assert!(!d.accepts(east));
    }
}
