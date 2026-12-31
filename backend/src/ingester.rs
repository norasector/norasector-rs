//! UDP framing is a little-endian u16 length followed by the TaggedOpusFrame in protocol/opus_frame.proto.
use crate::{bus::Bus, config::number};
use anyhow::Result;
use bytes::Bytes;
use prost::Message;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::net::UdpSocket;

#[derive(Clone, Message)]
pub struct Frame {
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
    #[prost(bytes = "bytes", tag = "7")]
    pub data: Bytes,
    #[prost(bool, tag = "8")]
    pub priority_broadcast: bool,
}
#[derive(Clone, Message)]
pub struct Activity {
    #[prost(uint32, tag = "1")]
    pub system_id: u32,
    #[prost(uint32, tag = "2")]
    pub tgid: u32,
    #[prost(message, optional, tag = "3")]
    pub ts: Option<prost_types::Timestamp>,
    #[prost(uint64, tag = "4")]
    pub last_seen_ms: u64,
    #[prost(uint32, tag = "5")]
    pub src_id: u32,
}

fn parse(data: &[u8]) -> Option<Frame> {
    let (header, payload) = data.split_at_checked(2)?;
    if usize::from(u16::from_le_bytes([header[0], header[1]])) != payload.len() {
        return None;
    }
    Frame::validated(payload)
}

impl Frame {
    pub fn validated(payload: &[u8]) -> Option<Self> {
        let frame = Self::decode(payload).ok()?;
        (frame.system_id > 0
            && frame.tgid > 0
            && !frame.data.is_empty()
            && frame.sample_length_microseconds <= 120000)
            .then_some(frame)
    }
}

pub async fn run(bus: Bus) -> Result<()> {
    let port = number("PORT", 8642u16)?;
    let socket = UdpSocket::bind(("0.0.0.0", port)).await?;
    tracing::info!(port, "Listening for Opus");
    // One FIFO per shard. A slow Redis write cannot reorder two packets on a talkgroup.
    let count = if std::env::var_os("INGEST_SHARDS").is_some() {
        number("INGEST_SHARDS", 8usize)?
    } else {
        number("LISTENERGOROUTINES", 8usize)?
    };
    anyhow::ensure!(
        (1..=128).contains(&count),
        "expected 1 to 128 ingest shards"
    );
    let mut senders = Vec::new();
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..count {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
        senders.push(tx);
        let mut redis = bus.write.clone();
        tasks.spawn(async move {
            let mut last = HashMap::new();
            let mut cleanup = Instant::now();
            while let Some(f) = rx.recv().await {
                let now = Instant::now();
                if cleanup.elapsed() >= Duration::from_secs(10) {
                    last.clear();
                    cleanup = now;
                }
                let key = (f.system_id, f.tgid);
                let mut pipe = redis::pipe();
                if last.get(&key).is_none_or(|&(ts, src)| {
                    src != f.src_id || now.duration_since(ts) >= Duration::from_millis(250)
                }) {
                    let active = Activity {
                        system_id: f.system_id,
                        tgid: f.tgid,
                        src_id: f.src_id,
                        ts: f.ts,
                        last_seen_ms: 0,
                    };
                    pipe.publish(
                        format!("sysid:{}:active_channel", f.system_id),
                        active.encode_to_vec(),
                    )
                    .ignore();
                    last.insert(key, (now, f.src_id));
                }
                pipe.publish(
                    format!("sysid:{}:tgid:{}", f.system_id, f.tgid),
                    f.encode_to_vec(),
                )
                .ignore();
                if let Err(error) = pipe.query_async::<()>(&mut redis).await {
                    tracing::warn!(%error,"Redis publish failed");
                }
            }
        });
    }
    let mut buf = [0; 65535];
    loop {
        let n = socket.recv(&mut buf).await?;
        if let Some(frame) = parse(&buf[..n]) {
            senders[frame.tgid as usize % count].send(frame).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_datagrams() {
        for bad in [&[][..], &[1], &[4, 0, 0], &[1, 0, 255], &[0, 0]] {
            assert!(parse(bad).is_none());
        }
    }

    #[test]
    fn receives_turbine_common_datagram() {
        let frame = parse(include_bytes!("../../tests/fixtures/opus-frame.bin")).unwrap();
        assert_eq!((frame.system_id, frame.tgid, frame.src_id), (42, 101, 77));
        assert_eq!(frame.sample_length_microseconds, 20_000);
        let ts = frame.ts.unwrap();
        assert_eq!((ts.seconds, ts.nanos), (1_700_000_000, 123_456_000));
        assert_eq!(frame.frame_number, 1 << 32);
        assert_eq!(frame.data.as_ref(), &[0xf8, 0xff, 0xfe]);
    }
}
