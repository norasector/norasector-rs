use std::sync::atomic::{AtomicBool, Ordering};
static DEBUG: AtomicBool = AtomicBool::new(false);
macro_rules! debug {
    ($($arg:tt)*) => {
        if crate::DEBUG.load(std::sync::atomic::Ordering::Relaxed) {
            eprintln!($($arg)*);
        }
    };
}
mod audio;
mod config;
mod p25;
use audio::{Audio, Resampler};
/// A system owns all protocol-specific state. The input loop shares one
/// signed IQ buffer across systems and fans their tagged PCM out to sinks.
trait RadioSystem: Send {
    fn process(&mut self, iq: &[u8], out: &mut Vec<Audio>, parallel: bool);
    fn flush(&mut self, _out: &mut Vec<Audio>) {}
    fn report(&self);
}

mod budget;
mod input;
mod metrics;
mod record;
mod stream;
use anyhow::{Context, Result, bail};
use config::Config;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
};
static STOP: AtomicBool = AtomicBool::new(false);

struct Output {
    tx: SyncSender<Arc<Audio>>,
    handle: thread::JoinHandle<Result<()>>,
    dropped: u64,
}
impl Output {
    fn spawn(
        name: &str,
        capacity: usize,
        worker: impl FnOnce(mpsc::Receiver<Arc<Audio>>) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let handle = thread::Builder::new().name(name.into()).spawn(move || {
            let result = worker(rx);
            if result.is_err() {
                STOP.store(true, Ordering::Relaxed);
            }
            result
        })?;
        Ok(Self {
            tx,
            handle,
            dropped: 0,
        })
    }
    fn send(&mut self, a: &Arc<Audio>) -> Result<()> {
        match self.tx.try_send(a.clone()) {
            Ok(()) => (),
            Err(TrySendError::Full(_)) => self.dropped += 1,
            Err(TrySendError::Disconnected(_)) => bail!("output stopped"),
        }
        Ok(())
    }
    fn finish(self) -> Result<()> {
        drop(self.tx);
        eprintln!(
            "{} dropped={}",
            self.handle.thread().name().unwrap_or("output"),
            self.dropped
        );
        self.handle
            .join()
            .map_err(|_| anyhow::anyhow!("output panicked"))?
    }
}
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut path = "turbine.yaml".to_string();
    let mut capture = None;
    let mut history = None;
    let mut signals = None;
    let mut publish_patches = false;
    let mut tones = vec![];
    let mut home = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-config" | "--config" => path = args.next().context("missing YAML path")?,
            "--home" => home = true,
            "--publish-patches" => publish_patches = true,
            "-debug" | "--debug" => DEBUG.store(true, Ordering::Relaxed),
            "--capture" => capture = Some(PathBuf::from(args.next().context("missing IQ path")?)),
            "--event-history" => {
                history = Some(PathBuf::from(
                    args.next().context("missing event directory")?,
                ))
            }
            "--signal-history" => {
                signals = Some(PathBuf::from(
                    args.next().context("missing signal directory")?,
                ))
            }
            "--watch-tones" | "--watch-holds" => {
                let mode = if arg == "--watch-holds" {
                    p25::Watch::Hold
                } else {
                    p25::Watch::Dispatch
                };
                for channel in args
                    .next()
                    .context("missing system:talkgroup list")?
                    .split(',')
                {
                    let (sys, tg) = channel
                        .split_once(':')
                        .context("expected system:talkgroup")?;
                    tones.push((sys.parse::<u32>()?, tg.parse::<u16>()?, mode));
                }
            }
            "-h" | "--help" | "-help" => {
                println!(
                    "turbine [-config turbine.yaml] [-debug] [--home] [--capture new.cs8] [--event-history DIR [--signal-history DIR] [--watch-tones SYSTEM:TGID,...] [--watch-holds SYSTEM:TGID,...]] [--publish-patches]"
                );
                return Ok(());
            }
            _ if arg.starts_with("-config=") || arg.starts_with("--config=") => {
                path = arg.split_once('=').unwrap().1.into()
            }
            _ => bail!("unknown argument: {arg}"),
        }
    }
    let mut cfg =
        Config::parse(&fs::read_to_string(&path).with_context(|| format!("reading {path}"))?)?;
    if home {
        cfg.use_home_outputs()?;
    }
    let raw_only = cfg.device == "hackrf" && !cfg.record_location.as_os_str().is_empty();
    anyhow::ensure!(
        signals.is_none() || (history.is_some() && !raw_only),
        "--signal-history requires --event-history and decoded input"
    );
    for &(id, tg, _) in &tones {
        anyhow::ensure!(
            history.is_some()
                && (1..u16::MAX).contains(&tg)
                && cfg.systems.iter().any(|s| s.id == id),
            "tone watches require --event-history and a configured system:talkgroup"
        );
    }
    let patch_server = if publish_patches {
        let recording = cfg
            .recording
            .as_ref()
            .context("--publish-patches requires a recording server")?;
        anyhow::ensure!(
            cfg.device != "file"
                && cfg.record_location.as_os_str().is_empty()
                && !recording.server.is_empty(),
            "--publish-patches requires a live receiver and recording server"
        );
        Some(recording.server.as_str())
    } else {
        None
    };
    let (metrics, writer) = metrics::Metrics::start(&cfg.influxdb)?;
    let mut systems: Vec<Box<dyn RadioSystem>> = vec![];
    for s in &cfg.systems {
        match s.system_type.as_str() {
            "p25" => systems.push(p25::receiver(
                cfg.band(),
                s,
                metrics.clone(),
                history.as_deref(),
                signals.as_deref(),
                &tones,
                patch_server,
            )?),
            other => bail!("unsupported system type {other}"),
        }
    }
    let mut file = if raw_only {
        Some(fs::File::create(&cfg.record_location)?)
    } else {
        capture.map(fs::File::create_new).transpose()?
    };
    ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))?;
    let mut outputs = vec![];
    if !raw_only && !cfg.output_destinations.is_empty() {
        let s = stream::Stream::new(&cfg.output_destinations, cfg.output_rate, metrics.clone())?;
        outputs.push(Output::spawn("stream", 32, move |rx| s.run(rx))?);
    }
    if !raw_only && let Some(r) = cfg.recording.clone() {
        let recorder = record::Recorder::new(r, cfg.output_rate)?;
        outputs.push(Output::spawn("record", 64, move |rx| recorder.run(rx))?);
    }
    let mut buffer = vec![];
    let (mut pairs, mut segments, mut samples) = (0u64, 0usize, 0usize);
    eprintln!(
        "starting {} center={} rate={}",
        cfg.device, cfg.center_freq, cfg.sample_rate
    );
    let mut publish = |buffer: &mut Vec<Audio>| -> Result<()> {
        for a in buffer.drain(..) {
            segments += 1;
            samples += a.samples.len();
            let a = Arc::new(a);
            let mut skipped = 0;
            for output in &mut outputs {
                let before = output.dropped;
                output.send(&a)?;
                skipped += output.dropped - before;
            }
            metrics.point(|| format!(
                r"voice.types.output,frequency={:.4}\ MHz samples_written={}i,bytes_written={}i,skipped_outputs={}i",
                a.freq as f64/1e6, a.samples.len(), a.samples.len()*4, skipped
            ));
        }
        Ok(())
    };
    let mut budget = budget::DecodeBudget::default();
    let result = input::run(&cfg, |iq| {
        pairs += iq.len() as u64 / 2;
        if let Some(f) = file.as_mut() {
            f.write_all(iq)?;
        }
        if raw_only {
            return Ok(());
        }
        let parallel = budget.parallel();
        let start = std::time::Instant::now();
        for s in &mut systems {
            s.process(iq, &mut buffer, parallel);
        }
        budget.observe(iq.len() / 2, cfg.sample_rate, start.elapsed());
        publish(&mut buffer)
    });
    for system in &mut systems {
        system.flush(&mut buffer);
    }
    let tail = publish(&mut buffer);
    let mut errors = vec![];
    for output in outputs {
        if let Err(err) = output.finish() {
            errors.push(err);
        }
    }
    for s in &systems {
        s.report();
    }
    drop(systems);
    drop(metrics);
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    eprintln!("iq_pairs={pairs} segments={segments} audio_samples={samples}");
    if let Some(err) = errors.pop() {
        return Err(err);
    }
    result.and(tail)
}
