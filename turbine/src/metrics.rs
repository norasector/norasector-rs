//! Optional InfluxDB v2 line protocol. Never block a DSP or UDP worker.
use crate::config::Influx;
use anyhow::{Result, ensure};
use curl::easy::Easy;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Default)]
pub struct Metrics(Option<SyncSender<String>>);

impl Metrics {
    pub fn start(cfg: &Influx) -> Result<(Self, Option<thread::JoinHandle<()>>)> {
        if cfg.host.is_empty() {
            return Ok((Self::default(), None));
        }
        ensure!(
            cfg.host.starts_with("http://") || cfg.host.starts_with("https://"),
            "invalid influxdb.host"
        );
        let mut easy = Easy::new();
        let url = format!(
            "{}/api/v2/write?org={}&bucket={}&precision=ns",
            cfg.host.trim_end_matches('/'),
            easy.url_encode(cfg.organization.as_bytes()),
            easy.url_encode(cfg.bucket.as_bytes())
        );
        let (tx, rx) = mpsc::sync_channel(4096);
        let handle = thread::Builder::new()
            .name("influx".into())
            .spawn(move || write_batches(&url, rx))?;
        Ok((Self(Some(tx)), Some(handle)))
    }
    pub fn point(&self, line: impl FnOnce() -> String) {
        if let Some(tx) = &self.0 {
            let ts = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let _ = tx.try_send(format!("{} {ts}\n", line()));
        }
    }
}
fn write_batches(url: &str, rx: Receiver<String>) {
    let mut data = String::new();
    loop {
        let until = Instant::now() + Duration::from_secs(1);
        let mut closed = false;
        while data.len() < 128 * 1024 {
            match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(line) => data.push_str(&line),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if !data.is_empty() {
            if let Err(e) = send(url, data.as_bytes()) {
                eprintln!("InfluxDB write failed: {e}");
            }
            data.clear();
        }
        if closed {
            return;
        }
    }
}
fn send(url: &str, body: &[u8]) -> Result<()> {
    let mut req = Easy::new();
    req.url(url)?;
    req.timeout(Duration::from_secs(3))?;
    let mut headers = curl::easy::List::new();
    headers.append("Content-Type: text/plain; charset=utf-8")?;
    req.http_headers(headers)?;
    req.post_fields_copy(body)?;
    req.write_function(|b| Ok(b.len()))?;
    req.perform()?;
    let code = req.response_code()?;
    ensure!((200..300).contains(&code), "status {code}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };
    #[test]
    fn flushes_influx_batch() {
        let http = TcpListener::bind("127.0.0.1:0").unwrap();
        let (metrics, writer) = Metrics::start(&Influx {
            host: format!("http://{}", http.local_addr().unwrap()),
            organization: "local test".into(),
            bucket: "rx".into(),
        })
        .unwrap();
        metrics.point(|| "p25.packet.processed,type=p25 group_grant=1i".into());
        drop(metrics);
        let (mut stream, _) = http.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line);
        }
        assert!(headers.contains("/api/v2/write?org=local%20test&bucket=rx&precision=ns"));
        let n = headers
            .to_lowercase()
            .lines()
            .find_map(|l| l.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut buf = vec![0; n];
        reader.read_exact(&mut buf).unwrap();
        assert!(buf.starts_with(b"p25.packet.processed,type=p25 group_grant=1i "));
        write!(
            stream,
            "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        writer.unwrap().join().unwrap();
    }
}
