//! Pre-Opus call grouping, encoding and durable NoraSector delivery.
//! The published .pending manifest uses the original Go field names.
use crate::{Audio, config::Recording};
use anyhow::{Context, Result, bail, ensure};
use curl::easy::{Easy, List};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    env,
    fs::{self, DirBuilder, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339, macros::format_description};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct Speaker {
    src: u32,
    pos: f64,
}
#[derive(Serialize, Deserialize)]
struct Metadata {
    system_id: u32,
    tgid: u32,
    timestamp: String,
    length_ms: usize,
    source_ids: Vec<u32>,
    speakers: Vec<Speaker>,
    correlation_id: String,
}
struct Call {
    meta: Metadata,
    freq: i64,
    start: OffsetDateTime,
    last: Instant,
    pcm: Vec<i16>,
}
impl Call {
    fn new(a: &Audio, rate: usize) -> Self {
        let start = OffsetDateTime::now_utc()
            - Duration::from_secs_f64(a.samples.len() as f64 / rate as f64);
        let meta = Metadata {
            system_id: a.system,
            tgid: a.group,
            timestamp: start.format(&Rfc3339).unwrap(),
            length_ms: 0,
            source_ids: vec![],
            speakers: vec![],
            correlation_id: Uuid::new_v4().to_string(),
        };
        Self {
            meta,
            freq: a.freq,
            start,
            last: Instant::now(),
            pcm: vec![],
        }
    }
    fn append(&mut self, a: &Audio, rate: usize) {
        self.last = Instant::now();
        if self.meta.speakers.last().map(|s| s.src) != Some(a.src) {
            self.meta.speakers.push(Speaker {
                src: a.src,
                pos: self.pcm.len() as f64 / rate as f64,
            });
            if a.src > 0 && !self.meta.source_ids.contains(&a.src) {
                self.meta.source_ids.push(a.src);
            }
        }
        self.pcm
            .extend(a.samples.iter().map(|v| (*v * 32768.) as i16));
        self.meta.length_ms = self.pcm.len() * 1000 / rate;
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Pending {
    call: Metadata,
    #[serde(rename = "WAV")]
    wav: PathBuf,
    upload: bool,
    transcribe: bool,
}
impl Pending {
    fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join("job.tmp");
        write_private(&path, &serde_json::to_vec(self)?)?;
        fs::rename(path, dir.join("job.json"))?;
        Ok(())
    }
}

fn mkdir(path: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    Ok(())
}
fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?
        .write_all(data)?;
    Ok(())
}
fn is_set(path: &Path) -> bool {
    !path.as_os_str().is_empty()
}

pub struct Recorder {
    cfg: Recording,
    rate: usize,
    key: String,
    ffmpeg: bool,
}
impl Recorder {
    pub fn new(mut cfg: Recording, rate: usize) -> Result<Self> {
        ensure!(
            is_set(&cfg.local_path) || !cfg.server.is_empty(),
            "recording requires local_path or server"
        );
        ensure!(
            cfg.transcribe_url.is_empty() || cfg.local_path.is_absolute(),
            "transcription requires an absolute local_path"
        );
        let key = env::var("NORASECTOR_API_KEY").unwrap_or_default();
        ensure!(
            cfg.server.is_empty() || !key.is_empty(),
            "set NORASECTOR_API_KEY to upload recordings"
        );
        let ffmpeg = Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        ensure!(
            ffmpeg || Path::new("/usr/bin/afconvert").exists(),
            "recording requires ffmpeg or afconvert"
        );
        if is_set(&cfg.local_path) {
            mkdir(&cfg.local_path)?;
        }
        if cfg.server.is_empty() && cfg.transcribe_url.is_empty() {
            cfg.spool_path.clear();
        } else {
            if !is_set(&cfg.spool_path) {
                let home = PathBuf::from(env::var_os("HOME").context("no HOME for default spool")?);
                let root = if cfg!(target_os = "macos") {
                    home.join("Library/Application Support")
                } else {
                    env::var_os("XDG_CONFIG_HOME")
                        .map(PathBuf::from)
                        .unwrap_or_else(|| home.join(".config"))
                };
                cfg.spool_path = root.join("turbine/pending");
            }
            mkdir(&cfg.spool_path)?;
        }
        Ok(Self {
            cfg,
            rate,
            key,
            ffmpeg,
        })
    }
    pub fn run(&self, input: Receiver<Arc<Audio>>) -> Result<()> {
        thread::scope(|scope| {
            let (wake, wait) = mpsc::sync_channel(1);
            if is_set(&self.cfg.spool_path) {
                scope.spawn(move || self.deliver(wait));
            }
            // A fixed number of encoders bounds the number of child processes.
            let (jobs, rx) = mpsc::sync_channel::<Call>(16);
            let rx = Arc::new(std::sync::Mutex::new(rx));
            let mut workers = vec![];
            for _ in 0..2 {
                let rx = rx.clone();
                let wake = wake.clone();
                workers.push(thread::Builder::new().spawn_scoped(scope, move || {
                    let mut failed = 0;
                    loop {
                        let next = rx.lock().unwrap().recv();
                        let Ok(call) = next else { break };
                        if let Err(err) = self.finish(call) {
                            failed += 1;
                            eprintln!("recording failed: {err:#}");
                        } else {
                            let _ = wake.try_send(());
                        }
                    }
                    failed
                })?);
            }
            drop(wake);
            let mut active = HashMap::new();
            let mut tick = Instant::now() + Duration::from_millis(250);
            loop {
                let item = input.recv_timeout(tick.saturating_duration_since(Instant::now()));
                let done = matches!(item, Err(RecvTimeoutError::Disconnected));
                if let Ok(a) = item {
                    let key = (a.system, a.group);
                    let c = active
                        .entry(key)
                        .or_insert_with(|| Call::new(&a, self.rate));
                    c.append(&a, self.rate);
                    if c.meta.length_ms >= 120000 {
                        jobs.send(active.remove(&key).unwrap())
                            .map_err(|_| anyhow::anyhow!("encoding workers stopped"))?;
                    }
                }
                if done || Instant::now() >= tick {
                    for (_, call) in
                        active.extract_if(|_, c| done || c.last.elapsed() >= Duration::from_secs(2))
                    {
                        if call.meta.length_ms >= 400 {
                            jobs.send(call)
                                .map_err(|_| anyhow::anyhow!("encoding workers stopped"))?;
                        }
                    }
                    tick = Instant::now() + Duration::from_millis(250);
                }
                if done {
                    break;
                }
            }
            drop(jobs);
            for worker in workers {
                ensure!(
                    worker.join().unwrap() == 0,
                    "one or more calls failed to encode"
                );
            }
            Ok(())
        })
    }
    fn finish(&self, call: Call) -> Result<()> {
        let remote = is_set(&self.cfg.spool_path);
        let root = if remote {
            &self.cfg.spool_path
        } else {
            &self.cfg.local_path
        };
        let id = call.meta.correlation_id.clone();
        let stage = root.join(format!(".encoding-{id}"));
        DirBuilder::new().mode(0o700).create(&stage)?;
        let result = (|| -> Result<()> {
            let mut wav = PathBuf::new();
            if is_set(&self.cfg.local_path) {
                let day = call
                    .start
                    .format(format_description!("[year]/[month]/[day]"))?;
                let folder = self
                    .cfg
                    .local_path
                    .join(call.meta.system_id.to_string())
                    .join(day);
                mkdir(&folder)?;
                wav = folder.join(format!(
                    "{id}-{}-{}_{}.wav",
                    call.meta.tgid,
                    call.start.unix_timestamp(),
                    call.freq
                ));
            }
            let upload = !self.cfg.server.is_empty();
            self.encode(&call.pcm, &stage, upload, &wav)?;
            if remote {
                let destination = root.join(format!("{id}.pending"));
                Pending {
                    call: call.meta,
                    wav,
                    upload,
                    transcribe: !self.cfg.transcribe_url.is_empty(),
                }
                .save(&stage)?;
                fs::rename(&stage, destination)?;
            } else {
                write_private(
                    &wav.with_extension("json"),
                    &serde_json::to_vec(&call.meta)?,
                )?;
            }
            Ok(())
        })();
        if stage.exists() {
            let _ = fs::remove_dir_all(stage);
        }
        result
    }
    fn encode(&self, pcm: &[i16], stage: &Path, upload: bool, wav: &Path) -> Result<()> {
        let path = stage.join("source.wav");
        let n = pcm.len() as u32 * 2;
        let mut data = Vec::with_capacity(n as usize + 44);
        data.extend(b"RIFF");
        data.extend((n + 36).to_le_bytes());
        data.extend(b"WAVEfmt ");
        for value in [
            16,
            0x10001,
            self.rate as u32,
            self.rate as u32 * 2,
            0x100002,
        ] {
            data.extend(value.to_le_bytes());
        }
        data.extend(b"data");
        data.extend(n.to_le_bytes());
        for x in pcm {
            data.extend(x.to_le_bytes());
        }
        write_private(&path, &data)?;
        let m4a = stage.join("call.m4a");
        let mut cmd;
        if self.ffmpeg {
            cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-v", "error", "-i"]).arg(&path);
            if upload {
                cmd.args(["-c:a", "aac", "-b:a", "48k"]).arg(&m4a);
            }
            if is_set(wav) {
                cmd.args(["-ar", "8000", "-c:a", "pcm_s16le"]).arg(wav);
            }
        } else {
            cmd = Command::new("/usr/bin/afconvert");
            cmd.arg(&path);
            if upload {
                cmd.arg("-o")
                    .arg(&m4a)
                    .args(["-f", "m4af", "-d", "aac", "-b", "48000"]);
            }
            if is_set(wav) {
                cmd.arg("-o")
                    .arg(wav)
                    .args(["-f", "WAVE", "-d", "LEI16@8000"]);
            }
        }
        let mut child = cmd.env_remove("NORASECTOR_API_KEY").spawn()?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "encoder exited {status}");
                break;
            }
            if start.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("encoding timed out")
            }
            thread::sleep(Duration::from_millis(20));
        }
        fs::remove_file(path)?;
        Ok(())
    }
    fn deliver(&self, wait: Receiver<()>) {
        let mut retry = HashMap::<PathBuf, (Instant, u64)>::new();
        loop {
            if let Ok(entries) = fs::read_dir(&self.cfg.spool_path) {
                for entry in entries.flatten() {
                    // On a service stop, leave the remaining jobs for restart.
                    if crate::STOP.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let dir = entry.path();
                    if !entry.file_type().is_ok_and(|t| t.is_dir())
                        || dir.extension().is_none_or(|v| v != "pending")
                    {
                        continue;
                    }
                    if retry.get(&dir).is_some_and(|(t, _)| *t > Instant::now()) {
                        continue;
                    }
                    if let Err(e) = self.deliver_one(&dir) {
                        let delay = retry.get(&dir).map_or(5, |(_, old)| (old * 2).min(300));
                        eprintln!("recording delivery deferred for {delay}s: {e:#}");
                        retry.insert(dir, (Instant::now() + Duration::from_secs(delay), delay));
                    } else {
                        retry.remove(&dir);
                    }
                }
            }
            if matches!(
                wait.recv_timeout(Duration::from_secs(5)),
                Err(RecvTimeoutError::Disconnected)
            ) {
                break;
            }
        }
    }
    fn deliver_one(&self, dir: &Path) -> Result<()> {
        let mut job: Pending = serde_json::from_slice(&fs::read(dir.join("job.json"))?)?;
        ensure!(
            !job.call.correlation_id.is_empty()
                && dir.file_stem().and_then(|name| name.to_str()) == Some(&job.call.correlation_id),
            "invalid spool manifest"
        );
        if job.upload {
            ensure!(
                !self.cfg.server.is_empty(),
                "pending upload requires server"
            );
            let boundary = Uuid::new_v4();
            let mut body = format!(
                "--{boundary}\r\nContent-Type: application/json\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: audio/m4a\r\n\r\n",
                serde_json::to_string(&job.call)?
            ).into_bytes();
            body.extend(fs::read(dir.join("call.m4a"))?);
            body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
            post(
                &format!("{}/recordings", self.cfg.server.trim_end_matches('/')),
                &format!("multipart/form-data; boundary={boundary}"),
                &self.key,
                &body,
            )?;
            job.upload = false;
            job.save(dir)?;
        }
        if job.transcribe {
            ensure!(
                !self.cfg.transcribe_url.is_empty(),
                "pending job requires transcribe_url"
            );
            let mut data = serde_json::to_value(&job.call)?;
            data["file_path"] = serde_json::to_value(&job.wav)?;
            data["src_ids"] = serde_json::to_value(&job.call.source_ids)?;
            post(
                &self.cfg.transcribe_url,
                "application/json",
                "",
                &serde_json::to_vec(&data)?,
            )?;
            job.transcribe = false;
            job.save(dir)?;
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

fn post(url: &str, kind: &str, key: &str, body: &[u8]) -> Result<()> {
    ensure!(
        url.starts_with("http://") || url.starts_with("https://"),
        "invalid HTTP endpoint"
    );
    let mut req = Easy::new();
    req.url(url)?;
    req.timeout(Duration::from_secs(60))?;
    let mut headers = List::new();
    headers.append(&format!("Content-Type: {kind}"))?;
    if !key.is_empty() {
        headers.append(&format!("X-API-Key: {key}"))?;
    }
    req.http_headers(headers)?;
    req.post_fields_copy(body)?;
    req.progress(true)?;
    req.progress_function(|_, _, _, _| !crate::STOP.load(std::sync::atomic::Ordering::Relaxed))?;
    req.write_function(|data| Ok(data.len()))?;
    req.perform()?;
    let status = req.response_code()?;
    ensure!((200..300).contains(&status), "HTTP status {status}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
    };

    fn sample(src: u32) -> Audio {
        Audio {
            system: 939,
            group: 100,
            src,
            freq: 851125000,
            samples: vec![0.; 4800],
        }
    }
    #[test]
    fn speaker_timeline() {
        let mut c = Call::new(&sample(7), 24000);
        for src in [7, 7, 0, 8, 7] {
            c.append(&sample(src), 24000);
        }
        assert_eq!(c.meta.length_ms, 1000);
        assert_eq!(c.meta.source_ids, [7, 8]);
        assert_eq!(c.meta.speakers.len(), 4);
        assert_eq!(c.meta.speakers[2].pos, 0.6);
    }

    #[test]
    fn recording_resume_after_transcriber_failure() {
        let base = env::temp_dir().join(Uuid::new_v4().to_string());
        let local_path = base.join("audio");
        let spool_path = base.join("pending");
        mkdir(&local_path).unwrap();
        mkdir(&spool_path).unwrap();
        let http = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", http.local_addr().unwrap());
        let rec = Recorder {
            cfg: Recording {
                local_path,
                spool_path: spool_path.clone(),
                server: address.clone(),
                transcribe_url: format!("{address}/transcribe"),
            },
            rate: 24000,
            key: "test-key".into(),
            ffmpeg: Command::new("ffmpeg").arg("-version").output().is_ok(),
        };
        let mut call = Call::new(&sample(7), 24000);
        call.append(&sample(7), 24000);
        call.append(&sample(8), 24000);
        let id = call.meta.correlation_id.clone();
        let dir = spool_path.join(format!("{id}.pending"));
        rec.finish(call).unwrap();
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("job.json")).unwrap()).unwrap();
        assert_eq!(manifest["Call"]["length_ms"], 400);
        assert_eq!(manifest["Upload"], true);
        let wav = fs::read(manifest["WAV"].as_str().unwrap()).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        let mock = thread::spawn(move || {
            for i in 0..3 {
                let (mut tcp, _) = http.accept().unwrap();
                let mut reader = BufReader::new(&tcp);
                let mut headers = String::new();
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    headers.push_str(&line);
                }
                let n: usize = headers
                    .to_lowercase()
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut body = vec![0; n];
                reader.read_exact(&mut body).unwrap();
                if i == 0 {
                    assert!(
                        headers.contains("POST /recordings ")
                            && headers.contains("X-API-Key: test-key")
                    );
                    let payload = String::from_utf8_lossy(&body);
                    assert!(
                        payload.contains("audio/m4a")
                            && payload.contains("ftyp")
                            && payload.contains(&id)
                    );
                } else {
                    assert!(
                        headers.contains("POST /transcribe ") && !headers.contains("X-API-Key")
                    );
                    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(data["correlation_id"], id);
                    assert_eq!(data["src_ids"], serde_json::json!([7, 8]));
                    assert_eq!(data["file_path"], manifest["WAV"]);
                }
                let status = if i == 1 { "503 Unavailable" } else { "200 OK" };
                write!(
                    tcp,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                )
                .unwrap();
            }
        });
        assert!(rec.deliver_one(&dir).is_err());
        let saved: Pending =
            serde_json::from_slice(&fs::read(dir.join("job.json")).unwrap()).unwrap();
        assert!(!saved.upload && saved.transcribe);
        rec.deliver_one(&dir).unwrap();
        assert!(!dir.exists());
        mock.join().unwrap();
        fs::remove_dir_all(base).unwrap();
    }
}
