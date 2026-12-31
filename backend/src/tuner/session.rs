use super::{
    hub::{Event, Hub},
    replay::{Buffer, Cursor},
};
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

const SPEAKER_TAIL: Duration = Duration::from_millis(300);
const MAX_FRAME_AGE: Duration = Duration::from_millis(300);

type Control = Arc<RTCDataChannel>;
type Command = (Request, Option<Control>);
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    TuneTgids(Tune),
    ReplayLive {
        channel: Channel,
        id: Uuid,
        request: u32,
    },
    PauseReplay {
        paused: bool,
    },
    GoLive,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Debug)]
pub struct Channel {
    pub system_id: u32,
    pub tgid: u32,
}
#[derive(Deserialize)]
struct Tune {
    #[serde(default)]
    live_replay: bool,
    hold_ms: Option<u64>,
    #[serde(deserialize_with = "tune_groups")]
    tgids: Groups,
    priority: Option<Channel>,
}
// Internally tagged serde enums buffer JSON object keys as strings. Restore
// the numeric system IDs used on the existing tune_tgids wire protocol.
fn tune_groups<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Groups, D::Error> {
    let groups = std::collections::BTreeMap::<String, Vec<u32>>::deserialize(d)?;
    groups
        .into_iter()
        .map(|(id, list)| Ok((id.parse().map_err(serde::de::Error::custom)?, list)))
        .collect()
}
#[derive(Default)]
struct Dial {
    tuned: Groups,
    live_replay: bool,
    replay: Option<Cursor>,
    replay_request_id: u32,
    priority: Channel,
    live: Channel,
    // During the reply window the speaker is silent but the dial stays put.
    held: Channel,
    hold: Duration,
    source: u32,
    broadcast: bool,
    // Multiple radio paths can carry the same announcement. Stick with the
    // first one until the copies end, even if the listener pinned a second.
    selected: Option<(Channel, Instant)>,
}
impl Dial {
    fn contains(&self, c: Channel) -> bool {
        self.tuned
            .get(&c.system_id)
            .is_some_and(|list| list.contains(&c.tgid))
    }
    fn accepts(&self, c: Channel) -> bool {
        let selected = if self.live.tgid != 0 {
            self.live
        } else {
            self.held
        };
        self.contains(c) && (selected.tgid == 0 || selected == c || self.priority == c)
    }
    fn hears_dispatch(&self, system: u32, dispatch: &Groups) -> bool {
        dispatch.get(&system).is_some_and(|channels| {
            channels.iter().any(|&tgid| {
                self.contains(Channel {
                    system_id: system,
                    tgid,
                })
            })
        })
    }
    fn route(
        &mut self,
        next: Channel,
        marked: bool,
        dispatch: &Groups,
        now: Instant,
    ) -> Option<bool> {
        if marked
            && dispatch
                .get(&next.system_id)
                .is_some_and(|c| c.contains(&next.tgid))
        {
            if !self.hears_dispatch(next.system_id, dispatch) {
                return None;
            }
            if let Some((leader, last)) = &mut self.selected
                && now.duration_since(*last) < Duration::from_secs(2)
                && *leader != next
            {
                *last = now;
                return None;
            }
            self.selected = Some((next, now));
            return Some(true);
        }
        if self.broadcast && self.live != next {
            return None;
        }
        self.accepts(next).then_some(false)
    }
    fn end_speech(&mut self) {
        let last = self.live;
        self.clear();
        if self.hold > SPEAKER_TAIL && self.contains(last) {
            self.held = last;
        }
    }
    fn clear(&mut self) {
        self.live = Channel::default();
        self.held = Channel::default();
        self.source = 0;
        self.broadcast = false;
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
            self.hold = Duration::from_millis(req.hold_ms.unwrap_or(1000).clamp(300, 2000));
            self.live_replay = req.live_replay;
            if !self.live_replay
                || self
                    .replay
                    .as_ref()
                    .is_some_and(|r| !self.contains(r.channel))
            {
                self.replay = None;
            }
            self.priority = req
                .priority
                .filter(|&c| self.contains(c))
                .unwrap_or_default();
            if !self.broadcast && !self.contains(self.live) && !self.contains(self.held) {
                self.clear();
            }
        }
        updates.push(json!({"type":"channels_tuned","tgids":self.tuned,"priority":self.priority}));
        updates
    }
    fn identity(&self) -> Value {
        json!({"type":"now_playing","active_tgid":self.live.tgid,"active_system_id":self.live.system_id,"active_source_id":self.source, "priority_broadcast":self.broadcast})
    }
    fn replay_request(&mut self, req: Request, buffer: &Buffer, now: Instant) {
        match req {
            Request::ReplayLive {
                channel,
                id,
                request,
            } => {
                // Both the authorized tune and exact call must match.
                self.replay_request_id = request;
                self.replay = if self.live_replay && self.contains(channel) {
                    buffer.begin(channel, id, now)
                } else {
                    None
                };
            }
            Request::GoLive => self.replay = None,
            Request::PauseReplay { paused } => {
                if let Some(r) = self.replay.as_mut() {
                    r.paused = paused;
                    r.next = now;
                }
            }
            _ => {}
        }
    }
    fn replay_state(&self, buffer: &Buffer, now: Instant) -> Value {
        let calls = self
            .tuned
            .iter()
            .flat_map(|(&system_id, groups)| {
                groups
                    .iter()
                    .filter_map(move |&tgid| buffer.visible(Channel { system_id, tgid }, now))
            })
            .collect::<Vec<_>>();
        let playing = self.replay.as_ref().and_then(|r| buffer.playing(r, now));
        json!({"calls": calls, "playing": playing, "request": self.replay_request_id})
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
            && let Ok(tune) = serde_json::from_slice::<Request>(&msg.data)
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
        if dial.live_replay {
            msg["replay"] = dial.replay_state(&hub.replay.lock().unwrap(), Instant::now());
        }
        if let Some(dc) = reply {
            send(dc, msg.to_string()).await?;
            msg.as_object_mut().unwrap().remove("replay");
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
        let mut last_audio = Instant::now();
        loop {
            let next_packet = dial.replay.as_ref().map(|r| r.next);
            tokio::select! {
                _ = sleep_until(next_packet.unwrap_or(last_audio)), if next_packet.is_some() => {
                    let packet = hub.replay.lock().unwrap().read(dial.replay.as_mut().unwrap(), Instant::now());
                    match packet {
                        Ok(Some(packet)) => {
                            self.track.write_sample(&Sample {
                                data: packet.data, duration: packet.duration, ..Default::default()
                            }).await?;
                        }
                        Ok(None) => {}
                        Err(()) => {
                            dial.replay = None;
                            self.report(hub, &dial, &reply).await?;
                        }
                    }
                }
                _ = self.closed.changed() => break,
                _ = heartbeat.tick() => {
                    let mut redis = hub.bus.write.clone();
                    let _: redis::RedisResult<()> = redis
                        .zadd("listeners:active", id, Utc::now().timestamp())
                        .await;
                }
                _ = tick.tick() => self.report(hub, &dial, &reply).await?,
                _ = sleep_until(last_audio + SPEAKER_TAIL), if dial.live.tgid != 0 => {
                    dial.end_speech();
                    self.report(hub, &dial, &reply).await?;
                }
                _ = sleep_until(last_audio + dial.hold), if dial.held.tgid != 0 => {
                    dial.held = Channel::default();
                }
                command = self.commands.recv() => {
                    let Some((request, channel)) = command else { break };
                    reply = channel;
                    match request {
                        Request::TuneTgids(tune) => {
                            for update in dial.tune(tune, &hub.catalog, admin, hub.limit) {
                                send(&self.control, update.to_string()).await?;
                            }
                        }
                        other => dial.replay_request(other, &hub.replay.lock().unwrap(), Instant::now()),
                    }
                    if dial.broadcast && !dial.hears_dispatch(dial.live.system_id, &hub.dispatch) {
                        dial.clear();
                        dial.selected = None;
                    }
                    self.report(hub, &dial, &reply).await?;
                }
                event = events.recv() => match event {
                    Ok(Event::Shutdown) | Err(RecvError::Closed) => break,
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
                        if received.elapsed() > MAX_FRAME_AGE {
                            continue;
                        }
                        let Some(broadcast) = dial.route(next, frame.priority_broadcast, &hub.dispatch, received) else { continue };

                        let micros = match frame.sample_length_microseconds {
                            0 => 40_000,
                            duration => duration,
                        };
                        // Keep tracking what is live during a replay, but only one
                        // source may write to this listener's Opus track at a time.
                        if dial.replay.is_none() {
                            self.track.write_sample(&Sample {
                                data: frame.data,
                                duration: Duration::from_micros(micros.into()),
                                ..Default::default()
                            }).await?;
                        }
                        last_audio = Instant::now();
                        dial.held = Channel::default();
                        if dial.live != next || dial.source != frame.src_id || dial.broadcast != broadcast {
                            dial.live = next;
                            dial.source = frame.src_id;
                            dial.broadcast = broadcast;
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
    fn accepts_original_and_replay_capable_dials() {
        for raw in [
            r#"{"type":"tune_tgids","tgids":{"939":[205]}}"#,
            r#"{"type":"tune_tgids","live_replay":true,"tgids":{"939":[205]}}"#,
        ] {
            let Request::TuneTgids(tune) = serde_json::from_str(raw).unwrap() else {
                panic!()
            };
            assert_eq!(tune.tgids[&939], [205]);
            assert_eq!(tune.live_replay, raw.contains("live_replay"));
        }
    }
    #[test]
    fn replay_is_scoped_to_the_authorized_tune() {
        let catalog = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/example"),
        )
        .unwrap();
        let now = Instant::now();
        let mut buffer = Buffer::default();
        let mut dial = Dial::default();
        let tune = |group| Tune {
            hold_ms: None,
            live_replay: true,
            tgids: Groups::from([(42, vec![group])]),
            priority: None,
        };
        for tgid in [101, 102] {
            buffer.push(
                &crate::ingester::Frame {
                    system_id: 42,
                    tgid,
                    data: bytes::Bytes::from_static(b"voice"),
                    ..Default::default()
                },
                now,
            );
        }
        dial.tune(tune(101), &catalog, false, 1);
        let state = dial.replay_state(&buffer, now);
        assert_eq!(state["calls"].as_array().unwrap().len(), 1);
        let id = state["calls"][0]["id"].clone();
        let play = |tgid| {
            serde_json::from_value(json!({
                "type":"replay_live", "id":id, "request":1, "channel":{"system_id":42,"tgid":tgid}
            }))
            .unwrap()
        };
        dial.replay_request(play(102), &buffer, now);
        assert!(dial.replay.is_none());
        dial.replay_request(play(101), &buffer, now);
        assert!(dial.replay.is_some());
        dial.tune(tune(102), &catalog, false, 1);
        assert!(dial.replay.is_none());
        // Even a previously valid ID must fail after a retune.
        dial.replay_request(play(101), &buffer, now);
        assert!(dial.replay.is_none());
    }
    #[test]
    fn mixed_restrictions_and_rejected_tunes() {
        let catalog = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/example"),
        )
        .unwrap();
        let mut dial = Dial::default();
        let tune = |list| Tune {
            hold_ms: None,
            live_replay: false,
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
    fn dispatch_preempts_once_without_changing_selection() {
        let a = Channel {
            system_id: 42,
            tgid: 101,
        };
        let b = Channel {
            system_id: 42,
            tgid: 102,
        };
        let fire = Channel {
            system_id: 42,
            tgid: 103,
        };
        let dispatch = Groups::from([(42, vec![101, 102])]);
        let now = Instant::now();
        for tgids in [vec![102], vec![101, 102]] {
            let mut d = Dial {
                tuned: Groups::from([(42, tgids)]),
                priority: b,
                live: b,
                ..Default::default()
            };
            assert_eq!(d.route(a, false, &dispatch, now), None);
            assert_eq!(d.route(a, true, &dispatch, now), Some(true));
            d.live = a;
            d.broadcast = true;
            assert_eq!(d.route(b, true, &dispatch, now), None);
            assert_eq!(d.route(b, false, &dispatch, now), None);
            assert_eq!(d.route(a, true, &dispatch, now), Some(true));
            assert_eq!(d.identity()["priority_broadcast"], true);
            d.clear();
            let released = now + SPEAKER_TAIL;
            assert_eq!(d.route(b, true, &dispatch, released), None);
            assert_eq!(d.route(b, false, &dispatch, released), Some(false));
            assert_eq!(
                d.route(b, true, &dispatch, now + Duration::from_secs(4)),
                Some(true)
            );
            assert_eq!(d.priority, b);
        }
        let mut d = Dial {
            tuned: Groups::from([(42, vec![103]), (43, vec![101])]),
            ..Default::default()
        };
        assert_eq!(d.route(a, true, &dispatch, now), None);
        assert_eq!(d.route(fire, true, &dispatch, now), Some(false));
        assert_eq!(d.route(a, true, &Groups::new(), now), None);
    }
    #[test]
    fn hold_is_bounded_per_listener_and_released_on_untune() {
        let catalog = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/example"),
        )
        .unwrap();
        let tune = |hold_ms, channels| Tune {
            hold_ms,
            live_replay: false,
            tgids: Groups::from([(42, channels)]),
            priority: None,
        };
        let mut dial = Dial::default();
        let first = Channel {
            system_id: 42,
            tgid: 101,
        };
        let second = Channel {
            system_id: 42,
            tgid: 102,
        };
        for (requested, expected) in [
            (None, 1000),
            (Some(0), 300),
            (Some(1500), 1500),
            (Some(u64::MAX), 2000),
        ] {
            dial.tune(tune(requested, vec![101, 102]), &catalog, false, 2);
            assert_eq!(dial.hold, Duration::from_millis(expected));
            dial.live = first;
            dial.end_speech();
            assert_eq!(dial.identity()["active_tgid"], 0);
            assert!(dial.accepts(first));
            assert_eq!(dial.accepts(second), expected == 300);
            dial.priority = second;
            assert!(dial.accepts(second));
            dial.tune(tune(requested, vec![102]), &catalog, false, 2);
            assert!(dial.accepts(second));
        }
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
            ..Default::default()
        };
        assert!(d.accepts(north) && d.accepts(east) && !d.accepts(other));
        d.clear();
        assert!(d.accepts(other));
        assert_eq!(d.identity()["active_source_id"], 0);
        d.tuned.remove(&939);
        assert!(!d.accepts(east));
    }
}
