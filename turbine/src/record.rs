//! Pre-Opus call grouping, encoding and durable NoraSector delivery.
//! The published .pending manifest uses the original Go field names.
use crate::{Audio, audio::Priority, config::Recording};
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
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    priority_broadcast: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    broadcast_patch: Option<Box<crate::audio::BroadcastPatch>>,
}
#[derive(Serialize, Deserialize)]
struct Metadata {
    system_id: u32,
    tgid: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    patch_sources: Vec<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    emergency: bool,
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
    pcm: Vec<i16>,
}
impl Call {
    fn new(a: &Audio, start: OffsetDateTime) -> Self {
        let meta = Metadata {
            system_id: a.system,
            tgid: a.group,
            patch_sources: vec![],
            emergency: false,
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
            pcm: vec![],
        }
    }
    fn append(&mut self, a: &Audio, samples: &[f32], rate: usize) {
        self.meta.emergency |= a.emergency;
        if let Some(group) = a.patch_from
            && !self.meta.patch_sources.contains(&group)
        {
            self.meta.patch_sources.push(group);
        }
        if self.meta.speakers.last().map(|s| s.src) != Some(a.src) {
            self.meta.speakers.push(Speaker {
                src: a.src,
                pos: self.pcm.len() as f64 / rate as f64,
                priority_broadcast: false,
                broadcast_patch: None,
            });
            if a.src > 0 && !self.meta.source_ids.contains(&a.src) {
                self.meta.source_ids.push(a.src);
            }
        }
        if a.priority == Priority::Start {
            let speaker = self.meta.speakers.last_mut().unwrap();
            speaker.priority_broadcast = true;
            speaker.broadcast_patch.clone_from(&a.broadcast_patch);
        }
        self.pcm
            .extend(samples.iter().map(|v| (*v * 32768.) as i16));
        self.meta.length_ms = self.pcm.len() * 1000 / rate;
    }
}

// Keep possible alert audio out of the call until the third beep resolves
// it. This also keeps speaker, patch and emergency metadata on the right side.
struct Track<'a> {
    rate: usize,
    jobs: &'a SyncSender<Call>,
    last: Instant,
    call: Option<Call>,
    pending: Vec<(OffsetDateTime, Arc<Audio>)>,
}
impl<'a> Track<'a> {
    fn new(rate: usize, jobs: &'a SyncSender<Call>) -> Self {
        Self {
            rate,
            jobs,
            last: Instant::now(),
            call: None,
            pending: vec![],
        }
    }
    fn push(&mut self, a: Arc<Audio>, end: OffsetDateTime) -> Result<()> {
        self.last = Instant::now();
        let start = end - Duration::from_secs_f64(a.samples.len() as f64 / self.rate as f64);
        // Confirmation arrives about 1.3 s after the first beep. Only then
        // close the old call, before writing the held audio to a fresh one.
        if a.priority == Priority::Start {
            self.close()?;
        }
        if a.priority != Priority::Pending {
            self.flush_pending()?;
        }
        match a.priority {
            Priority::Onset(offset) => {
                if offset > 0 {
                    self.write(&a, &a.samples[..offset], start)?;
                }
                let onset = start + Duration::from_secs_f64(offset as f64 / self.rate as f64);
                self.pending.push((onset, a));
            }
            Priority::Pending => self.pending.push((start, a)),
            _ => self.write(&a, &a.samples, start)?,
        }
        Ok(())
    }
    fn flush_pending(&mut self) -> Result<()> {
        for (start, a) in std::mem::take(&mut self.pending) {
            let offset = match a.priority {
                Priority::Onset(n) => n,
                _ => 0,
            };
            self.write(&a, &a.samples[offset..], start)?;
        }
        Ok(())
    }
    fn write(&mut self, a: &Audio, samples: &[f32], start: OffsetDateTime) -> Result<()> {
        let call = self.call.get_or_insert_with(|| Call::new(a, start));
        call.append(a, samples, self.rate);
        if call.meta.length_ms >= 120_000 {
            self.close()?;
        }
        Ok(())
    }
    fn close(&mut self) -> Result<()> {
        if let Some(call) = self.call.take().filter(|c| c.meta.length_ms >= 400) {
            self.jobs
                .send(call)
                .map_err(|_| anyhow::anyhow!("encoding workers stopped"))?;
        }
        Ok(())
    }
    fn finish(mut self) -> Result<()> {
        self.flush_pending()?;
        self.close()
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
                    active
                        .entry(key)
                        .or_insert_with(|| Track::new(self.rate, &jobs))
                        .push(a, OffsetDateTime::now_utc())?;
                }
                if done || Instant::now() >= tick {
                    for (_, track) in
                        active.extract_if(|_, c| done || c.last.elapsed() >= Duration::from_secs(2))
                    {
                        track.finish()?;
                    }
                    tick = Instant::now() + Duration::from_millis(250);
                }
                if done {
                    break;
                }
            }
            drop(active);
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
    post_timeout(url, kind, key, body, Duration::from_secs(60))
}
pub(crate) fn post_timeout(
    url: &str,
    kind: &str,
    key: &str,
    body: &[u8],
    timeout: Duration,
) -> Result<()> {
    ensure!(
        url.starts_with("http://") || url.starts_with("https://"),
        "invalid HTTP endpoint"
    );
    let mut req = Easy::new();
    req.url(url)?;
    req.timeout(timeout)?;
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
            ..Default::default()
        }
    }
    fn append(call: &mut Call, a: &Audio) {
        call.append(a, &a.samples, 24000);
    }
    #[test]
    fn speaker_timeline() {
        let mut c = Call::new(&sample(7), OffsetDateTime::UNIX_EPOCH);
        for src in [7, 7, 0, 8, 7] {
            append(&mut c, &sample(src));
        }
        assert_eq!(c.meta.length_ms, 1000);
        assert_eq!(c.meta.source_ids, [7, 8]);
        assert_eq!(c.meta.speakers.len(), 4);
        assert_eq!(c.meta.speakers[2].pos, 0.6);
    }

    fn record(frames: Vec<Audio>) -> Vec<Call> {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut track = Track::new(24000, &tx);
        let mut end = OffsetDateTime::UNIX_EPOCH;
        for a in frames {
            end += Duration::from_secs_f64(a.samples.len() as f64 / 24000.);
            track.push(Arc::new(a), end).unwrap();
        }
        track.finish().unwrap();
        rx.try_iter().collect()
    }

    #[test]
    fn interruption_splits_at_first_beep_even_without_a_speaker_change() {
        for src in [7, 8] {
            let mut prior = sample(7);
            prior.emergency = true;
            prior.patch_from = Some(40);
            let mut a = sample(src);
            a.freq += 25000;
            a.patch_from = Some(50);
            a.priority = Priority::Onset(0);
            a.samples.fill(0.5);
            let mut frames = vec![prior.clone(), prior, a.clone()];
            a.priority = Priority::Pending;
            frames.extend(vec![a.clone(); 5]);
            a.priority = Priority::Start;
            a.broadcast_patch = Some(Box::new(crate::audio::BroadcastPatch {
                origin: 50,
                members: vec![a.group, 60],
            }));
            frames.push(a.clone());
            a.priority = Priority::Live;
            frames.push(a);
            frames.push(sample(9));
            let calls = record(frames);
            let [before, alert] = &calls[..] else {
                panic!("expected two calls")
            };
            assert_eq!(before.meta.length_ms, 400);
            assert_eq!(before.meta.source_ids, [7]);
            assert_eq!(before.meta.patch_sources, [40]);
            assert!(before.meta.emergency);
            assert!(!before.meta.speakers[0].priority_broadcast);
            assert!(before.pcm.iter().all(|&v| v == 0));
            assert_ne!(before.meta.correlation_id, alert.meta.correlation_id);
            assert_eq!(alert.start - before.start, Duration::from_millis(400));
            assert_eq!(alert.freq, before.freq + 25000);
            assert_eq!(alert.meta.length_ms, 1800);
            assert_eq!(alert.meta.source_ids, [src, 9]);
            assert_eq!(alert.meta.patch_sources, [50]);
            assert!(!alert.meta.emergency);
            assert!(alert.pcm[..38400].iter().all(|&v| v == 16384));
            assert_eq!(alert.meta.speakers[0].pos, 0.);
            assert!(alert.meta.speakers[0].priority_broadcast);
            assert_eq!(
                alert.meta.speakers[0]
                    .broadcast_patch
                    .as_ref()
                    .unwrap()
                    .origin,
                50
            );
            assert_eq!(alert.meta.speakers[1].pos, 1.6);
        }
    }

    #[test]
    fn rejected_and_unfinished_tones_keep_their_audio_and_speakers() {
        let mut frames = vec![];
        for (i, priority) in [
            Priority::Normal,
            Priority::Onset(0),
            Priority::Pending,
            Priority::Normal,
            Priority::Onset(0),
            Priority::Pending,
        ]
        .into_iter()
        .enumerate()
        {
            let mut a = sample(i as u32 + 1);
            a.priority = priority;
            a.samples.fill(i as f32 / 8.);
            frames.push(a);
        }
        let calls = record(frames);
        assert_eq!(calls.len(), 1);
        let c = &calls[0];
        assert_eq!(c.meta.length_ms, 1200);
        assert_eq!(c.meta.source_ids, [1, 2, 3, 4, 5, 6]);
        for (i, s) in c.meta.speakers.iter().enumerate() {
            assert_eq!(s.pos, i as f64 / 5.);
            assert!(!s.priority_broadcast);
            assert_eq!(c.pcm[i * 4800], i as i16 * 4096);
        }
    }

    #[test]
    fn only_the_confirmed_candidate_moves_to_the_alert() {
        let mut a = sample(8);
        let mut frames = vec![sample(7)];
        for priority in [
            Priority::Onset(0),
            Priority::Onset(960), // the real first beep starts 40 ms into this batch
            Priority::Pending,
            Priority::Start,
        ] {
            a.priority = priority;
            frames.push(a.clone());
        }
        frames[2].samples[..960].fill(-0.5);
        frames[2].samples[960..].fill(0.5);
        let calls = record(frames);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].meta.length_ms, 440);
        assert_eq!(calls[0].pcm.last(), Some(&-16384));
        assert_eq!(calls[1].pcm.first(), Some(&16384));
        assert_eq!(calls[1].start - calls[0].start, Duration::from_millis(440));
        assert_eq!(calls[1].meta.length_ms, 560);
        assert!(calls[1].meta.speakers[0].priority_broadcast);
    }

    #[test]
    fn priority_patch_stays_with_the_alert_speaker_through_a_repatch_and_spooling() {
        let mut a = sample(7);
        let mut call = Call::new(&a, OffsetDateTime::UNIX_EPOCH);
        append(&mut call, &a);
        // An old pending job has no patch evidence on its speaker.
        let legacy = serde_json::to_value(&call.meta).unwrap();
        assert!(legacy["speakers"][0].get("broadcast_patch").is_none());
        call.meta = serde_json::from_value(legacy).unwrap();
        a.patch_from = Some(50);
        a.priority = crate::audio::Priority::Start;
        a.broadcast_patch = Some(Box::new(crate::audio::BroadcastPatch {
            origin: 50,
            members: vec![a.group, 65, 67],
        }));
        append(&mut call, &a);
        let mut speech = sample(7);
        speech.freq += 25000;
        speech.patch_from = Some(51);
        append(&mut call, &speech);
        append(&mut call, &sample(8));

        let stored: Metadata =
            serde_json::from_slice(&serde_json::to_vec(&call.meta).unwrap()).unwrap();
        let speakers = serde_json::to_value(&stored.speakers).unwrap();
        assert_eq!(stored.patch_sources, [50, 51]);
        assert_eq!(speakers[0]["priority_broadcast"], true);
        assert_eq!(
            speakers[0]["broadcast_patch"],
            serde_json::json!({"origin":50,"members":[a.group,65,67]})
        );
        assert!(speakers[1].get("broadcast_patch").is_none());
    }

    #[test]
    fn optional_patch_and_emergency_fields_survive_spooling() {
        let mut a = sample(7);
        let mut call = Call::new(&a, OffsetDateTime::UNIX_EPOCH);
        let legacy = serde_json::to_value(&call.meta).unwrap();
        assert!(legacy.get("patch_sources").is_none() && legacy.get("emergency").is_none());
        call.meta = serde_json::from_value(legacy).unwrap();
        a.emergency = true;
        a.patch_from = Some(50);
        append(&mut call, &a);
        a.emergency = false;
        append(&mut call, &a);
        let stored: Metadata =
            serde_json::from_slice(&serde_json::to_vec(&call.meta).unwrap()).unwrap();
        assert!(stored.emergency);
        assert_eq!(stored.patch_sources, [50]);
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
        let mut call = Call::new(&sample(7), OffsetDateTime::UNIX_EPOCH);
        append(&mut call, &sample(7));
        append(&mut call, &sample(8));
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
