//! One independently paced mono Opus stream per system and talkgroup.
//! Encode and write on a single thread so datagrams stay ordered.
use crate::{Audio, audio::Priority, config::Destination};
use anyhow::{Context, Result, ensure};
use prost::Message;
use std::{
    collections::{HashMap, VecDeque},
    ffi::{c_int, c_void},
    net::{ToSocketAddrs, UdpSocket},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant, SystemTime},
};

// TaggedOpusFrame in protocol/opus_frame.proto.
#[derive(Clone, PartialEq, Message)]
pub struct Packet {
    #[prost(uint32, tag = "1")]
    pub system_id: u32,
    #[prost(uint32, tag = "2")]
    pub tgid: u32,
    #[prost(uint32, tag = "3")]
    pub src_id: u32,
    #[prost(uint32, tag = "4")]
    pub sample_length_microseconds: u32,
    #[prost(message, optional, tag = "5")]
    pub ts: Option<prost_types::Timestamp>,
    #[prost(uint64, tag = "6")]
    pub frame_number: u64,
    #[prost(bytes = "vec", tag = "7")]
    pub data: Vec<u8>,
    #[prost(bool, tag = "8")]
    pub priority_broadcast: bool,
}

impl Packet {
    fn datagram(&self) -> Result<Vec<u8>> {
        let size = u16::try_from(self.encoded_len()).context("Opus frame exceeds wire length")?;
        let mut buf = Vec::with_capacity(usize::from(size) + 2);
        buf.extend_from_slice(&size.to_le_bytes());
        self.encode(&mut buf)?;
        Ok(buf)
    }
}

#[link(name = "opus")]
unsafe extern "C" {
    fn opus_encoder_create(
        rate: c_int,
        channels: c_int,
        application: c_int,
        error: *mut c_int,
    ) -> *mut c_void;
    fn opus_encoder_destroy(enc: *mut c_void);
    fn opus_encoder_ctl(enc: *mut c_void, request: c_int, ...) -> c_int;
    fn opus_encode_float(
        enc: *mut c_void,
        pcm: *const f32,
        n: c_int,
        buf: *mut u8,
        max: c_int,
    ) -> c_int;
}
struct Opus(*mut c_void);
impl Drop for Opus {
    fn drop(&mut self) {
        unsafe {
            opus_encoder_destroy(self.0);
        }
    }
}
impl Opus {
    fn new(rate: usize) -> Result<Self> {
        let mut err = 0;
        let ptr = unsafe { opus_encoder_create(rate as c_int, 1, 2048, &mut err) };
        ensure!(
            err == 0 && !ptr.is_null(),
            "creating Opus VOIP encoder: {err}"
        );
        let enc = Self(ptr);
        // OPUS_SET_MAX_BANDWIDTH(NARROWBAND), OPUS_SET_PACKET_LOSS_PERC(5).
        for (ctl, value) in [(4004, 1101), (4014, 5)] {
            let status = unsafe { opus_encoder_ctl(ptr, ctl, value) };
            ensure!(status == 0, "Opus ctl {ctl}: {status}");
        }
        Ok(enc)
    }
    fn encode(&self, pcm: &[f32]) -> Result<Vec<u8>> {
        let mut buf = [0; 4096];
        let n = unsafe {
            opus_encode_float(
                self.0,
                pcm.as_ptr(),
                pcm.len() as c_int,
                buf.as_mut_ptr(),
                4096,
            )
        };
        ensure!(n > 0, "Opus encode failed: {n}");
        Ok(buf[..n as usize].to_vec())
    }
}
struct Encoder {
    opus: Opus,
    rate: usize,
    src: u32,
    seq: u64,
    buffer: Vec<f32>,
    queue: VecDeque<Packet>,
    next: Instant,
    flush: Instant,
    // Hold only an unresolved tone sequence, starting at this frame number.
    pending: Option<(u64, Instant)>,
    priority: bool,
}
impl Encoder {
    fn new(rate: usize) -> Result<Self> {
        Ok(Self {
            opus: Opus::new(rate)?,
            rate,
            src: 0,
            seq: 0,
            buffer: vec![],
            queue: VecDeque::new(),
            next: Instant::now(),
            flush: Instant::now(),
            pending: None,
            priority: false,
        })
    }
    fn packet(&mut self, n: usize) -> Result<()> {
        let data = self.opus.encode(&self.buffer[..n])?;
        self.buffer.drain(..n);
        self.queue.push_back(Packet {
            src_id: self.src,
            sample_length_microseconds: (n * 1000000 / self.rate) as u32,
            frame_number: self.seq,
            data,
            priority_broadcast: self.priority,
            ..Default::default()
        });
        self.seq += 1;
        Ok(())
    }
    fn append(&mut self, a: &Audio) -> Result<()> {
        if let Priority::Onset(offset) = a.priority {
            self.pending = None;
            if offset > 0 {
                self.append_pcm(a.src, Priority::Normal, &a.samples[..offset])?;
            }
            return self.append_pcm(a.src, Priority::Pending, &a.samples[offset..]);
        }
        self.append_pcm(a.src, a.priority, &a.samples)
    }
    fn append_pcm(&mut self, src: u32, status: Priority, samples: &[f32]) -> Result<()> {
        let priority = matches!(status, Priority::Start | Priority::Live);
        if !self.buffer.is_empty()
            && (self.src != src
                || priority != self.priority
                || (status == Priority::Pending && self.pending.is_none()))
        {
            self.packet(self.buffer.len())?;
        }
        let now = Instant::now();
        if status == Priority::Pending {
            let first = self.pending.map_or(self.seq, |(first, _)| first);
            // Bound the delay even for a malformed sequence of repeated short pulses.
            self.pending =
                (self.seq - first < 45).then(|| (first, now + Duration::from_millis(480)));
        } else if let Some((first, _)) = self.pending.take()
            && status == Priority::Start
        {
            for packet in self
                .queue
                .iter_mut()
                .rev()
                .take_while(|p| p.frame_number >= first)
            {
                packet.priority_broadcast = true;
            }
        }
        self.priority = priority;
        self.src = src;
        self.buffer.extend_from_slice(samples);
        let n = self.rate / 25;
        while self.buffer.len() >= n {
            self.packet(n)?;
        }
        self.flush = Instant::now() + Duration::from_millis(60);
        Ok(())
    }
    fn hold_until(&self) -> Option<Instant> {
        let (first, until) = self.pending?;
        (self.queue.front()?.frame_number >= first).then_some(until)
    }
    fn deadline(&self) -> Option<Instant> {
        if let Some(until) = self.hold_until() {
            return Some(until);
        }
        if !self.queue.is_empty() {
            Some(self.next)
        } else if !self.buffer.is_empty() {
            Some(self.flush.max(self.next))
        } else {
            None
        }
    }
}
pub struct Stream {
    metrics: crate::metrics::Metrics,
    destinations: Vec<UdpSocket>,
    rate: usize,
}
impl Stream {
    pub fn new(
        dests: &[Destination],
        rate: usize,
        metrics: crate::metrics::Metrics,
    ) -> Result<Self> {
        let mut destinations = vec![];
        for d in dests {
            let addr = (d.host.as_str(), d.port)
                .to_socket_addrs()?
                .next()
                .context("empty UDP destination")?;
            let sock = UdpSocket::bind(if addr.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            })?;
            sock.connect(addr)?;
            destinations.push(sock);
        }
        Ok(Self {
            destinations,
            rate,
            metrics,
        })
    }
    pub fn run(self, rx: Receiver<Arc<Audio>>) -> Result<()> {
        let mut encoders = HashMap::<(u32, u32), Encoder>::new();
        let mut draining = false;
        let mut packets = 0u64;
        loop {
            let now = Instant::now();
            let mut wake = None::<Instant>;
            for (&(system_id, tgid), e) in &mut encoders {
                if draining || e.pending.is_some_and(|(_, until)| now >= until) {
                    e.pending = None;
                }
                if e.queue.is_empty() && !e.buffer.is_empty() && (draining || now >= e.flush) {
                    e.packet(e.buffer.len())?;
                }
                if now >= e.next
                    && e.hold_until().is_none()
                    && let Some(mut p) = e.queue.pop_front()
                {
                    if now - e.next > Duration::from_millis(20) {
                        e.next = now;
                    }
                    p.system_id = system_id;
                    p.tgid = tgid;
                    p.ts = Some((SystemTime::now() - (now - e.next)).into());
                    e.next += Duration::from_micros(p.sample_length_microseconds as u64);
                    let buf = p.datagram()?;
                    let mut success = true;
                    for socket in &self.destinations {
                        if let Err(err) = socket.send(&buf) {
                            success = false;
                            eprintln!("UDP write failed: {err}");
                        }
                    }
                    if e.queue.is_empty() {
                        e.flush = now + Duration::from_millis(60);
                    }
                    self.metrics.point(||format!(
                        "opus.sent_frame,channel_type=voice,system_id={system_id},tgid={tgid} bytes_written={}i,frame_length={}i,encoded_length={}i,sent={}i,dropped={}i",
                        buf.len(),p.data.len(),buf.len()-2,u8::from(success),u8::from(!success)));
                    packets += 1;
                }
                if let Some(t) = e.deadline() {
                    wake = Some(wake.map_or(t, |old| old.min(t)));
                }
            }
            if draining && wake.is_none() {
                break;
            }
            let wait = wake.map_or(Duration::from_secs(60), |t| {
                t.saturating_duration_since(Instant::now())
            });
            if draining {
                std::thread::sleep(wait);
                continue;
            }
            match rx.recv_timeout(wait) {
                Ok(a) => {
                    let e = match encoders.entry((a.system, a.group)) {
                        std::collections::hash_map::Entry::Vacant(e) => {
                            e.insert(Encoder::new(self.rate)?)
                        }
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    };
                    if e.queue.len() < 50
                        || (e.queue.len() < 100
                            && (e.pending.is_some()
                                || e.queue.front().is_some_and(|p| p.priority_broadcast)))
                    {
                        e.append(&a)?;
                    } else {
                        eprintln!("UDP backlog, dropping audio for {}", a.group);
                    }
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => draining = true,
            }
        }
        eprintln!("Opus packets={packets}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn priority_includes_buffered_beeps_but_neither_adjacent_call() {
        for decision in [Priority::Normal, Priority::Start] {
            let mut e = Encoder::new(8000).unwrap();
            let mut a = Audio {
                src: 7,
                samples: vec![0.; 160],
                ..Default::default()
            };
            a.samples.resize(320, 0.);
            a.priority = Priority::Onset(160);
            e.append(&a).unwrap();
            a.samples.truncate(160);
            a.priority = Priority::Pending;
            for _ in 0..62 {
                e.append(&a).unwrap();
            }
            assert_eq!(e.hold_until(), None);
            assert!(!e.queue.pop_front().unwrap().priority_broadcast);
            assert!(e.hold_until().is_some());
            a.priority = decision;
            e.append(&a).unwrap();
            assert_eq!(e.hold_until(), None);
            a.priority = Priority::Normal;
            a.samples.resize(320, 0.);
            e.append(&a).unwrap();
            assert!(!e.queue.pop_back().unwrap().priority_broadcast);
            assert_eq!(
                e.queue
                    .iter()
                    .map(|p| p.sample_length_microseconds)
                    .sum::<u32>(),
                1_280_000
            );
            assert!(
                e.queue
                    .iter()
                    .all(|p| p.priority_broadcast == (decision == Priority::Start))
            );
        }
    }

    #[test]
    fn matches_turbine_common_datagram() {
        let packet = Packet {
            system_id: 42,
            tgid: 101,
            src_id: 77,
            sample_length_microseconds: 20_000,
            ts: Some(prost_types::Timestamp {
                seconds: 1_700_000_000,
                nanos: 123_456_000,
            }),
            frame_number: 1 << 32,
            data: vec![0xf8, 0xff, 0xfe],
            priority_broadcast: false,
        };
        let expected = include_bytes!("../../tests/fixtures/opus-frame.bin");
        assert_eq!(packet.datagram().unwrap().as_slice(), expected);
    }

    #[test]
    fn source_changes_flush_partial_frames_at_every_rate() {
        for rate in [8000, 12000, 16000, 24000, 48000] {
            let mut encoder = Encoder::new(rate).unwrap();
            let mut audio = Audio {
                system: 939,
                group: 12,
                src: 7,
                freq: 851125000,
                samples: vec![0.; rate * 180 / 1000],
                ..Default::default()
            };
            encoder.append(&audio).unwrap();
            audio.src = 8;
            audio.samples.resize(rate / 25, 0.);
            encoder.append(&audio).unwrap();
            let packets = encoder.queue;
            assert_eq!(packets.len(), 6);
            assert_eq!(packets[4].src_id, 7);
            assert_eq!(packets[4].sample_length_microseconds, 20000);
            assert_eq!(packets[5].src_id, 8);
            assert_eq!(packets[5].sample_length_microseconds, 40000);
            assert_eq!(packets[5].frame_number, 5);
        }
    }
}
