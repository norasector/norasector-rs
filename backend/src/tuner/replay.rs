//! One bounded copy of each live Opus call per tuner. A listener owns only
//! a cursor. The radio audio, codec and RTP track stay unchanged.
use super::session::Channel;
use crate::ingester::Frame;
use bytes::Bytes;
use chrono::Utc;
use serde::Serialize;
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;
use uuid::Uuid;

// Same boundaries as Turbine's recorder. Keep the tail available while the
// recording is encoded and uploaded. A reader can outlive that grace period.
const GAP: Duration = Duration::from_secs(2);
const LIMIT: Duration = Duration::from_secs(120);
const GRACE: Duration = Duration::from_secs(12);
const BUDGET: usize = 16 * 1024 * 1024;
const MAX_CALLS: usize = 256;

#[derive(Clone)]
pub struct Packet {
    pub data: Bytes,
    pub duration: Duration,
}

struct Call {
    channel: Channel,
    start_ms: i64,
    last: Instant,
    keep: Instant,
    duration: Duration,
    last_priority: bool,
    packets: Vec<Packet>,
    bytes: usize,
    overflow: bool,
}

#[derive(Default)]
pub struct Buffer {
    latest: HashMap<Channel, Uuid>,
    calls: HashMap<Uuid, Call>,
    bytes: usize,
}

#[derive(Serialize)]
pub struct Transmission {
    #[serde(flatten)]
    channel: Channel,
    id: Uuid,
    start_ms: i64,
    duration_ms: u64,
    live: bool,
}

pub struct Cursor {
    id: Uuid,
    pub channel: Channel,
    index: usize,
    position: Duration,
    pub next: Instant,
    pub paused: bool,
}

#[derive(Serialize)]
pub struct Playing {
    #[serde(flatten)]
    call: Transmission,
    position_ms: u64,
    paused: bool,
}

impl Call {
    fn describe(&self, id: Uuid, now: Instant) -> Transmission {
        Transmission {
            id,
            channel: self.channel,
            start_ms: self.start_ms,
            duration_ms: self.duration.as_millis() as u64,
            live: now.duration_since(self.last) < Duration::from_millis(550),
        }
    }
}

impl Buffer {
    pub fn push(&mut self, frame: &Frame, now: Instant) {
        let channel = Channel {
            system_id: frame.system_id,
            tgid: frame.tgid,
        };
        let duration = Duration::from_micros(match frame.sample_length_microseconds {
            0 => 40_000,
            n => n.into(),
        });
        let current = self.latest.get(&channel).copied().filter(|id| {
            let call = &self.calls[id];
            // Turbine marks the buffered first beep once the sequence is confirmed.
            now.duration_since(call.last) < GAP
                && call.duration < LIMIT
                && (!frame.priority_broadcast || call.last_priority)
        });
        let id = match current {
            Some(id) => id,
            None => {
                if self.calls.len() >= MAX_CALLS {
                    return;
                }
                let id = Uuid::new_v4();
                let start_ms = frame
                    .ts
                    .as_ref()
                    .and_then(|t| chrono::DateTime::from_timestamp(t.seconds, t.nanos as u32))
                    .unwrap_or_else(Utc::now)
                    .timestamp_millis();
                self.latest.insert(channel, id);
                self.calls.insert(
                    id,
                    Call {
                        channel,
                        start_ms,
                        last: now,
                        keep: now,
                        duration: Duration::ZERO,
                        last_priority: false,
                        packets: Vec::new(),
                        bytes: 0,
                        overflow: false,
                    },
                );
                id
            }
        };
        let c = self.calls.get_mut(&id).unwrap();
        c.last = now;
        c.last_priority = frame.priority_broadcast;
        c.keep = now + GRACE;
        c.duration += duration;
        // Account for packet metadata and spare vector capacity. Never offer
        // the tail of a call as a complete replay if storage was exhausted.
        let charge = frame.data.len() + 128;
        if self.bytes + charge > BUDGET || c.overflow {
            c.overflow = true;
            return;
        }
        self.bytes += charge;
        c.bytes += charge;
        c.packets.push(Packet {
            data: frame.data.clone(),
            duration,
        });
    }

    pub fn expire(&mut self, now: Instant) {
        self.calls.retain(|id, c| {
            if now < c.keep {
                return true;
            }
            self.bytes -= c.bytes;
            if self.latest.get(&c.channel) == Some(id) {
                self.latest.remove(&c.channel);
            }
            false
        });
    }

    pub fn visible(&self, channel: Channel, now: Instant) -> Option<Transmission> {
        let id = *self.latest.get(&channel)?;
        let c = self.calls.get(&id)?;
        (!c.overflow && now.duration_since(c.last) < GRACE).then(|| c.describe(id, now))
    }

    pub fn begin(&self, channel: Channel, id: Uuid, now: Instant) -> Option<Cursor> {
        let call = self.calls.get(&id)?;
        if call.channel != channel || call.overflow || now.duration_since(call.last) >= GRACE {
            return None;
        }
        Some(Cursor {
            channel,
            id,
            next: now,
            position: Duration::ZERO,
            index: 0,
            paused: false,
        })
    }

    pub fn playing(&self, reader: &Cursor, now: Instant) -> Option<Playing> {
        let c = self.calls.get(&reader.id)?;
        Some(Playing {
            call: c.describe(reader.id, now),
            position_ms: reader.position.as_millis() as u64,
            paused: reader.paused,
        })
    }

    // Ok(None) waits for the live writer. Err means return to scanning.
    pub fn read(&mut self, reader: &mut Cursor, now: Instant) -> Result<Option<Packet>, ()> {
        let c = self.calls.get_mut(&reader.id).ok_or(())?;
        if c.overflow || now.duration_since(c.last) > LIMIT + GRACE {
            return Err(());
        }
        c.keep = now + GRACE;
        if reader.paused {
            reader.next = now + Duration::from_millis(500);
            return Ok(None);
        }
        if let Some(packet) = c.packets.get(reader.index) {
            reader.index += 1;
            reader.position += packet.duration;
            // Bound catch-up bursts after a slow write or scheduler pause.
            if now.duration_since(reader.next) > packet.duration {
                reader.next = now;
            }
            reader.next += packet.duration;
            return Ok(Some(packet.clone()));
        }
        if now.duration_since(c.last) >= GAP || self.latest.get(&c.channel) != Some(&reader.id) {
            return Err(());
        }
        reader.next = now + Duration::from_millis(20);
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CH: Channel = Channel {
        system_id: 42,
        tgid: 101,
    };
    fn frame(n: u8) -> Frame {
        Frame {
            system_id: CH.system_id,
            tgid: CH.tgid,
            src_id: n as u32,
            sample_length_microseconds: 40_000,
            data: Bytes::from(vec![n]),
            ..Default::default()
        }
    }
    #[test]
    fn replay_reads_the_opening_and_follows_only_that_call() {
        let t = Instant::now();
        let mut b = Buffer::default();
        b.push(&frame(1), t);
        let id = b.visible(CH, t).unwrap().id;
        let mut a = b.begin(CH, id, t).unwrap();
        assert!(
            b.begin(
                Channel {
                    system_id: 43,
                    ..CH
                },
                id,
                t
            )
            .is_none()
        );
        assert!(b.begin(CH, Uuid::new_v4(), t).is_none());
        assert_eq!(b.read(&mut a, t).unwrap().unwrap().data[0], 1);
        assert_eq!(a.next, t + Duration::from_millis(40));
        assert!(
            b.read(&mut a, t + Duration::from_millis(40))
                .unwrap()
                .is_none()
        );
        let later = t + Duration::from_millis(880);
        b.push(&frame(2), later);
        let mut other = b.begin(CH, id, later).unwrap();
        other.paused = true;
        assert!(b.read(&mut other, later).unwrap().is_none());
        assert_eq!(b.read(&mut a, later).unwrap().unwrap().data[0], 2);
        assert_eq!(b.playing(&a, later).unwrap().position_ms, 80);
        assert_eq!(b.playing(&other, later).unwrap().position_ms, 0);
        b.push(&frame(3), later + GAP);
        assert_ne!(b.visible(CH, later + GAP).unwrap().id, id);
        assert!(b.read(&mut a, later + GAP).is_err());
        other.paused = false;
        for n in [1, 2] {
            assert_eq!(b.read(&mut other, later + GAP).unwrap().unwrap().data[0], n);
        }
        assert!(b.read(&mut other, later + GAP).is_err());
        b.expire(later + GAP + GRACE);
        assert!(b.calls.is_empty() && b.latest.is_empty());
        assert_eq!(b.bytes, 0);
    }
    #[test]
    fn priority_replay_begins_on_the_first_marked_packet_and_keeps_the_speech() {
        let t = Instant::now();
        let mut b = Buffer::default();
        b.push(&frame(1), t);
        let before = b.visible(CH, t).unwrap().id;
        let mut old = b.begin(CH, before, t).unwrap();
        for n in 2..=4 {
            let mut f = frame(n);
            f.priority_broadcast = n < 4;
            b.push(&f, t);
        }
        let alert = b.visible(CH, t).unwrap();
        assert_ne!(alert.id, before);
        assert_eq!(alert.duration_ms, 120);
        assert_eq!(b.read(&mut old, t).unwrap().unwrap().data[0], 1);
        assert!(b.read(&mut old, t).is_err());
        let mut replay = b.begin(CH, alert.id, t).unwrap();
        for n in 2..=4 {
            assert_eq!(b.read(&mut replay, t).unwrap().unwrap().data[0], n);
        }
        let mut next = frame(5);
        next.priority_broadcast = true;
        b.push(&next, t);
        assert_ne!(b.visible(CH, t).unwrap().id, alert.id);
    }
    #[test]
    fn capped_and_expired_calls_are_not_offered() {
        let t = Instant::now();
        let mut b = Buffer::default();
        b.push(&frame(1), t);
        let id = b.visible(CH, t).unwrap().id;
        let mut reader = b.begin(CH, id, t).unwrap();
        b.bytes = BUDGET;
        b.push(&frame(2), t);
        assert!(b.visible(CH, t).is_none());
        assert!(b.begin(CH, id, t).is_none());
        assert!(b.read(&mut reader, t).is_err());
        let mut b = Buffer::default();
        b.push(&frame(1), t);
        let id = b.visible(CH, t).unwrap().id;
        let mut reader = b.begin(CH, id, t).unwrap();
        b.read(&mut reader, t + Duration::from_secs(9)).unwrap();
        assert!(b.visible(CH, t + GRACE).is_none());
        assert!(b.begin(CH, id, t + GRACE).is_none());
        b.expire(t + GRACE);
        assert!(b.playing(&reader, t + GRACE).is_some());
    }
}
