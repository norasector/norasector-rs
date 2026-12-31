//! Optional, local P25 signaling history. No samples enter the writer queue.
mod archive;
mod tone;

use super::{
    Grant, Watch,
    patch::{Change, Patches},
};
use crate::{Audio, config::Band};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs::{self, DirBuilder, OpenOptions},
    io::{BufWriter, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::mpsc::{self, SyncSender},
    thread,
};
use uuid::Uuid;

const SECONDS: u64 = 60;
const KEEP: usize = 100;
const MAX_RECORDS: usize = 65536;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Event {
    Control {
        freq: i64,
        nac: u16,
        mfid: u8,
        opcode: u8,
        block: [u8; 12],
    },
    Grant(Grant),
    Mac {
        #[serde(skip)]
        watched: bool,
        nac: u16,
        group: u32,
        fast: bool,
        data: [u8; 21],
    },
    Regroup {
        nac: u16,
        via: &'static str,
        command: super::patch::Command,
    },
    Patch(Change),
    Voice {
        nac: u16,
        group: u32,
        src: u32,
        freq: i64,
        ms: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        tone_onset_ms: Option<u32>,
        emergency: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        tone_ids: Option<[u8; 4]>,
    },
    PriorityBroadcast {
        nac: u16,
        group: u32,
        hz: u32,
    },
    Tone {
        nac: u16,
        group: u32,
        hz: u32,
    },
    Status {
        links: Vec<(u16, u16, u16)>,
        held: Vec<(u32, u64, u64)>,
    },
    Tick,
}

#[derive(Clone, Serialize)]
struct Record {
    sample: u64,
    unix_ms: i64,
    #[serde(skip)]
    dropped: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    trigger: Option<&'static str>,
    #[serde(flatten)]
    event: Event,
}

pub(super) struct Capture {
    tx: Option<SyncSender<Record>>,
    writer: Option<thread::JoinHandle<()>>,
    band: Band,
    watches: HashMap<u32, Watch>,
    // One detector per on-air group and NAC, before patch fan-out.
    tones: HashMap<(u16, u32), tone::Detector>,
    now: u64,
    next_tick: u64,
    next_status: Option<u64>,
    dropped: u64,
}

impl Capture {
    pub fn start(
        dir: &Path,
        signals: Option<&Path>,
        system: u32,
        site: &'static str,
        band: Band,
        watches: &[(u32, u16, Watch)],
    ) -> Result<Self> {
        let dir = dir.join(format!("{system}-{site}"));
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let mut selected = HashMap::new();
        for &(id, tg, mode) in watches {
            if id == system {
                let previous = selected.insert(u32::from(tg), mode);
                anyhow::ensure!(
                    previous.is_none_or(|p| p == mode),
                    "conflicting tone watches for {id}:{tg}"
                );
            }
        }
        let dispatch = selected
            .values()
            .filter(|&&mode| mode == Watch::Dispatch)
            .count();
        let archive = signals
            .map(|root| archive::Archive::open(root, system, site, band.rate))
            .transpose()?;
        let (tx, rx) = mpsc::sync_channel(8192);
        let writer = thread::Builder::new()
            .name("p25-history".into())
            .spawn(move || {
                let mut history = History::new(system, site, band.rate, dir);
                history.archive = archive;
                for record in rx {
                    history.push(record);
                }
                history.finish(true);
                if let Some(a) = history.archive.as_mut() {
                    a.flush();
                }
            })?;
        eprintln!(
            "P25 event history system={system} site={site} seconds={SECONDS} tone_watches={dispatch} hold_watches={}",
            selected.len() - dispatch
        );
        Ok(Self {
            tx: Some(tx),
            writer: Some(writer),
            band,
            watches: selected,
            tones: HashMap::new(),
            now: 0,
            next_tick: 0,
            next_status: signals.map(|_| 0),
            dropped: 0,
        })
    }

    fn send(&mut self, sample: u64, event: Event) {
        let unix_ms = (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64;
        let record = Record {
            sample,
            unix_ms,
            dropped: self.dropped,
            trigger: None,
            event,
        };
        if self.tx.as_ref().unwrap().try_send(record).is_err() {
            self.dropped += 1;
            if self.dropped.is_power_of_two() {
                eprintln!("P25 event history queue drops={}", self.dropped);
            }
        }
    }

    pub fn held(&self, now: u64, patches: &Patches) -> Vec<(u32, u64, u64)> {
        // Use the same one-way links as audio. Recompute on every snapshot
        // so a removed member stops inheriting the hold immediately.
        let mut live = BTreeMap::new();
        for (&(nac, group), detector) in &self.tones {
            if let Some((age, left)) = detector.marker.timing(now, u64::from(self.band.rate)) {
                for tg in std::iter::once(group).chain(patches.members(nac, group)) {
                    // Prefer the freshest evidence if two sources overlap.
                    let value = live.entry(tg).or_insert((left, age));
                    *value = (*value).max((left, age));
                }
            }
        }
        live.into_iter()
            .map(|(tg, (left, age))| (tg, age, left))
            .collect()
    }

    pub fn advance(&mut self, now: u64, patches: &Patches) -> bool {
        self.now = now;
        if !patches.changes.is_empty() {
            self.tones.retain(|&(nac, group), _| {
                self.watches.contains_key(&group)
                    || patches
                        .members(nac, group)
                        .any(|tg| self.watches.contains_key(&tg))
            });
        }
        let mut changed = false;
        if now >= self.next_tick {
            let rate = u64::from(self.band.rate);
            self.next_tick = now + rate / 4;
            for d in self.tones.values_mut() {
                changed |= d.marker.tick(now, rate);
            }
            self.send(now, Event::Tick);
        }
        changed
    }
    pub fn block(&mut self, now: u64, freq: i64, nac: u16, block: [u8; 12]) {
        self.send(
            now,
            Event::Control {
                freq,
                nac,
                mfid: block[1],
                opcode: block[0] & 63,
                block,
            },
        );
    }
    pub fn patch(&mut self, now: u64, change: Change) {
        self.send(now, Event::Patch(change));
    }
    pub fn regroup(
        &mut self,
        now: u64,
        nac: u16,
        via: &'static str,
        command: super::patch::Command,
    ) {
        self.send(now, Event::Regroup { nac, via, command });
    }
    pub fn grant(&mut self, now: u64, g: Grant) {
        self.send(now, Event::Grant(g));
    }
    // Periodic snapshots make an arbitrary slice independently readable,
    // even when a patch or hold started in an older file.
    pub fn status(&mut self, now: u64, patches: &super::patch::Patches, marker: bool) {
        if let Some(next) = self.next_status
            && (now >= next || marker || !patches.changes.is_empty())
        {
            self.next_status = Some(now + u64::from(self.band.rate));
            self.send(
                now,
                Event::Status {
                    links: patches.snapshot(),
                    held: self.held(now, patches),
                },
            );
        }
    }
    pub fn signaling(&mut self, now: u64, nac: u16, group: u32, fast: bool, data: [u8; 21]) {
        let watched = self.watches.contains_key(&group);
        if watched || self.next_status.is_some() {
            self.send(
                now,
                Event::Mac {
                    watched,
                    nac,
                    group,
                    fast,
                    data,
                },
            );
        }
    }
    fn log_voice(&mut self, now: u64, nac: u16, a: &Audio) {
        self.send(
            now,
            Event::Voice {
                nac,
                group: a.group,
                src: a.src,
                freq: a.freq,
                ms: (a.samples.len() * 1000 / self.band.output) as u32,
                tone_onset_ms: match a.priority {
                    crate::audio::Priority::Onset(n) if n > 0 => {
                        Some((n * 1000 / self.band.output) as u32)
                    }
                    _ => None,
                },
                emergency: a.emergency,
                tone_ids: (a.tone_ids != [0; 4]).then_some(a.tone_ids),
            },
        );
    }

    pub fn annotate_voice(&mut self, now: u64, nac: u16, a: &mut Audio, patches: &Patches) {
        use crate::audio::Priority;
        let group = a.group;
        // A patch can carry the watched group's marker on a different
        // supergroup. Never extend the priority broadcast watch that way.
        let mode = match self.watches.get(&group) {
            Some(&mode) => mode,
            None if patches
                .members(nac, group)
                .any(|tg| self.watches.contains_key(&tg)) =>
            {
                Watch::Hold
            }
            None => {
                self.log_voice(now, nac, a);
                return;
            }
        };
        let detector = self.tones.entry((nac, group)).or_default();
        a.priority = if mode == Watch::Dispatch {
            detector.priority.observe(now, self.band, a)
        } else {
            Priority::Normal
        };
        let candidate = detector
            .observe(now, self.band, a)
            .filter(|hz| mode == Watch::Dispatch || hz.abs_diff(687) <= 8);
        self.log_voice(now, nac, a);
        if a.priority == Priority::Start {
            // The console may release the patch between beeps and speech.
            // Only publish the dispatch groups watched on this site and NAC.
            let members: Vec<_> = patches
                .members(nac, a.group)
                .filter(|tg| self.watches.get(tg) == Some(&Watch::Dispatch))
                .collect();
            if !members.is_empty() {
                a.broadcast_patch = Some(Box::new(crate::audio::BroadcastPatch {
                    origin: a.group,
                    members,
                }));
            }
            eprintln!(
                "P25 priority tones system={} group={group} sample={now}",
                a.system
            );
            self.send(
                now,
                Event::PriorityBroadcast {
                    nac,
                    group,
                    hz: 1000,
                },
            );
        } else if let Some(hz) = candidate {
            self.send(now, Event::Tone { nac, group, hz });
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Only shutdown may wait for the filesystem. Close an unfinished
        // event with its actual end time, including very short file replays.
        let _ = self.tx.take().unwrap().send(Record {
            sample: self.now,
            unix_ms: 0,
            dropped: self.dropped,
            event: Event::Tick,
            trigger: None,
        });
        if self.writer.take().unwrap().join().is_err() {
            eprintln!("P25 event history writer stopped unexpectedly");
        }
    }
}

struct Window {
    first: u64,
    until: u64,
    unix_ms: i64,
}

struct History {
    system: u32,
    site: &'static str,
    rate: u64,
    dir: PathBuf,
    now: u64,
    ring: VecDeque<Record>,
    pending: VecDeque<Window>,
    emergency: HashMap<(u16, u32), u64>,
    overflow: Option<u64>,
    archive: Option<archive::Archive>,
    dropped: u64,
}

impl History {
    fn new(system: u32, site: &'static str, rate: u32, dir: PathBuf) -> Self {
        Self {
            system,
            site,
            rate: rate.into(),
            dir,
            now: 0,
            ring: VecDeque::new(),
            pending: VecDeque::new(),
            emergency: HashMap::new(),
            overflow: None,
            archive: None,
            dropped: 0,
        }
    }
    fn push(&mut self, mut r: Record) {
        if r.dropped != self.dropped {
            self.overflow = Some(self.now);
            self.dropped = r.dropped;
        }
        self.now = r.sample;
        self.finish(false);
        let span = SECONDS * self.rate;
        let earliest = self
            .pending
            .front()
            .map_or(self.now, |w| w.first)
            .saturating_sub(span);
        while self.ring.front().is_some_and(|item| item.sample < earliest) {
            self.ring.pop_front();
        }
        let emergency = match &r.event {
            Event::Tick => {
                self.emergency
                    .retain(|_, last| self.now - *last < 3 * self.rate);
                return;
            }
            Event::Patch(c) if c.action == "add" => {
                r.trigger = Some("patch");
                None
            }
            Event::Tone { .. } => {
                r.trigger = Some("tone_candidate");
                None
            }
            Event::PriorityBroadcast { .. } => {
                r.trigger = Some("priority_broadcast");
                None
            }
            Event::Control { nac, block, .. } => {
                super::control::emergency_group(*block).map(|tg| (*nac, tg))
            }
            Event::Grant(g) if g.emergency == Some(true) => Some((g.nac, g.group)),
            Event::Voice {
                nac,
                group,
                emergency: true,
                ..
            } => Some((*nac, *group)),
            _ => None,
        };
        if let Some(key) = emergency
            && self
                .emergency
                .insert(key, self.now)
                .is_none_or(|last| self.now - last >= 3 * self.rate)
        {
            r.trigger = Some("emergency");
        }
        if let Some(archive) = self.archive.as_mut() {
            archive.push(&r);
        }
        // Keep the original trigger ring's capacity for watched channels.
        if matches!(
            r.event,
            Event::Status { .. } | Event::Mac { watched: false, .. }
        ) {
            return;
        }
        if r.trigger.is_some() {
            // Coalesce a burst of related triggers. Limit extensions so a
            // busy site never postpones publication indefinitely.
            if let Some(w) = self.pending.back_mut()
                && self.now <= w.first + span
            {
                w.until = self.now + span;
            } else {
                self.pending.push_back(Window {
                    first: self.now,
                    until: self.now + span,
                    unix_ms: r.unix_ms,
                });
            }
        }
        if self.ring.len() >= MAX_RECORDS {
            self.overflow = self.ring.pop_front().map(|r| r.sample);
        }
        self.ring.push_back(r);
    }

    fn finish(&mut self, shutdown: bool) {
        while self
            .pending
            .front()
            .is_some_and(|w| shutdown || w.until < self.now)
        {
            let w = self.pending.pop_front().unwrap();
            if let Err(e) = self.save(w) {
                eprintln!("P25 event history save failed: {e:#}");
            }
        }
    }

    fn save(&self, w: Window) -> Result<()> {
        #[derive(Serialize)]
        struct Snapshot<'a> {
            system: u32,
            site: &'static str,
            sample_rate: u64,
            start_sample: u64,
            trigger_sample: u64,
            end_sample: u64,
            partial: bool,
            records: Vec<&'a Record>,
        }
        let span = SECONDS * self.rate;
        let start = w.first.saturating_sub(span);
        let end = w.until.min(self.now);
        let snapshot = Snapshot {
            system: self.system,
            site: self.site,
            sample_rate: self.rate,
            start_sample: start,
            trigger_sample: w.first,
            end_sample: end,
            partial: w.first < span || end < w.until || self.overflow.is_some_and(|s| s >= start),
            records: self
                .ring
                .iter()
                .filter(|r| (start..=end).contains(&r.sample))
                .collect(),
        };
        let file = self
            .dir
            .join(format!("p25-{}-{}.json", w.unix_ms, Uuid::new_v4()));
        let tmp = file.with_extension("tmp");
        let mut output = BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?,
        );
        let result = (|| -> Result<()> {
            serde_json::to_writer(&mut output, &snapshot)?;
            output.flush()?;
            fs::rename(&tmp, &file)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result?;
        eprintln!(
            "P25 event saved system={} site={} records={} partial={} path={}",
            self.system,
            self.site,
            snapshot.records.len(),
            snapshot.partial,
            file.display()
        );
        self.prune()
    }

    fn prune(&self) -> Result<()> {
        let mut paths = vec![];
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some((time, id)) = name
                .to_str()
                .and_then(|n| n.strip_prefix("p25-"))
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.split_once('-'))
                && time.parse::<u64>().is_ok()
                && Uuid::parse_str(id).is_ok()
                && entry.file_type()?.is_file()
            {
                paths.push(entry.path());
            }
        }
        paths.sort_unstable();
        for path in paths.iter().rev().skip(KEEP) {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::os::unix::fs::PermissionsExt;
    pub(super) fn row(sample: u64, event: Event) -> Record {
        Record {
            sample,
            unix_ms: 1_700_000_000_000 + sample as i64,
            dropped: 0,
            trigger: None,
            event,
        }
    }
    fn grant(emergency: bool) -> Event {
        Event::Grant(Grant {
            group: 7,
            emergency: Some(emergency),
            ..Default::default()
        })
    }
    fn saved(dir: &Path) -> Value {
        let paths: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].extension().unwrap(), "json");
        assert_eq!(
            paths[0].metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        serde_json::from_slice(&fs::read(&paths[0]).unwrap()).unwrap()
    }
    pub(super) fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&d).unwrap();
        d
    }
    #[test]
    fn rolling_window_inclusive_edges_and_duplicate_emergencies() {
        let dir = temp();
        let mut h = History::new(42, "primary", 1000, dir.clone());
        for t in [0, 9999, 10000, 70000, 70100, 130000, 130001] {
            h.push(row(t, grant(t == 70000 || t == 70100)));
        }
        let doc = saved(&dir);
        let records = doc["records"].as_array().unwrap();
        assert_eq!(
            records
                .iter()
                .map(|r| r["sample"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [10000, 70000, 70100, 130000]
        );
        assert_eq!(records[1]["trigger"], "emergency");
        assert!(records[2].get("trigger").is_none());
        assert_eq!(doc["partial"], false);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn overlapping_patch_and_tone_extend_until_quiet_even_without_traffic() {
        let dir = temp();
        let mut h = History::new(42, "primary", 1000, dir.clone());
        h.push(row(
            70000,
            Event::Patch(Change {
                action: "add",
                nac: 1,
                supergroup: 7,
                member: 8,
            }),
        ));
        h.push(row(
            80000,
            Event::Tone {
                nac: 1,
                group: 7,
                hz: 900,
            },
        ));
        h.push(row(130100, Event::Tick));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        h.push(row(140001, Event::Tick));
        let doc = saved(&dir);
        assert_eq!(doc["trigger_sample"], 70000);
        assert_eq!(doc["end_sample"], 140000);
        assert_eq!(doc["records"][1]["trigger"], "tone_candidate");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn preserves_the_first_beep_inside_a_voice_batch() {
        use crate::audio::Priority;
        let dir = temp();
        let band = Band {
            rate: 1000,
            center: 1,
            output: 8000,
        };
        let mut h =
            Capture::start(&dir, None, 42, "primary", band, &[(42, 7, Watch::Dispatch)]).unwrap();
        let patches = Patches::new(42, band.rate);
        let mut a = Audio {
            group: 7,
            src: 8,
            tone_ids: [0, 0, 32, 32],
            samples: (0..640)
                .map(|n| {
                    if n < 320 {
                        0.
                    } else {
                        (std::f32::consts::TAU * n as f32 / 8.).sin()
                    }
                })
                .collect(),
            ..Default::default()
        };
        h.annotate_voice(80, 1, &mut a, &patches);
        assert_eq!(a.priority, Priority::Onset(320));
        drop(h);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn priority_capture_distinguishes_tone_codes_from_emergency() {
        use super::super::patch::Command;
        let dir = temp();
        let band = Band {
            rate: 1000,
            center: 1,
            output: 8000,
        };
        let watches = [7, 8, 9, 10, 11].map(|tg| (42, tg, Watch::Dispatch));
        let mut h = Capture::start(&dir, None, 42, "primary", band, &watches).unwrap();
        let mut patches = Patches::new(42, band.rate);
        let link = |a, b, c| Command::tsbk(&[0x80, 0x90, 0, 7, 0, a, 0, b, 0, c, 0, 0]).unwrap();
        patches.apply(1, link(8, 9, 10), 0);
        patches.apply(2, link(11, 0, 0), 0); // A different NAC.
        patches.apply(1, link(12, 0, 0), 0); // Not a watched dispatch group.
        h.signaling(0, 1, 13, true, [0; 21]); // Outside the dispatch watches.
        h.signaling(0, 1, 7, true, [0x80; 21]);
        let mut starts = 0;
        for i in 0..75 {
            let tone = i % 25 < 13;
            let mut a = Audio {
                group: 7,
                src: 8,
                samples: vec![0.; 160],
                ..Default::default()
            };
            if tone {
                a.tone_ids[0] = 32;
                for (n, x) in a.samples.iter_mut().enumerate() {
                    *x = (std::f32::consts::TAU * n as f32 / 8.).sin();
                }
            }
            h.annotate_voice(i * 20, 1, &mut a, &patches);
            if a.priority == crate::audio::Priority::Start {
                starts += 1;
                let mut copies = vec![];
                patches.route(1, a, &mut copies);
                assert_eq!(copies.len(), 5);
                for copy in copies {
                    let patch = copy.broadcast_patch.unwrap();
                    assert_eq!(patch.origin, 7);
                    assert_eq!(patch.members, [8, 9, 10]);
                }
            } else {
                assert!(a.broadcast_patch.is_none());
            }
        }
        h.advance(62000, &patches);
        drop(h);
        assert_eq!(starts, 1);
        let doc = saved(&dir.join("42-primary"));
        let records = doc["records"].as_array().unwrap();
        assert_eq!(records[0]["kind"], "mac");
        assert_eq!(records[0]["group"], 7);
        assert_eq!(records[1]["tone_ids"][0], 32);
        assert_eq!(
            records
                .iter()
                .filter_map(|r| r["trigger"].as_str())
                .collect::<Vec<_>>(),
            vec!["priority_broadcast"]
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn hold_only_watch_never_marks_or_buffers_a_priority_broadcast() {
        let dir = temp();
        let band = Band {
            rate: 1000,
            center: 1,
            output: 8000,
        };
        let mut h =
            Capture::start(&dir, None, 42, "primary", band, &[(42, 7, Watch::Hold)]).unwrap();
        let patches = Patches::new(42, band.rate);
        for i in 0..75 {
            let pulse = i % 25 < 13;
            let mut a = Audio {
                src: 9,
                group: 7,
                tone_ids: [if pulse { 32 } else { 0 }, 0, 0, 0],
                samples: (0..160)
                    .map(|n| {
                        if pulse {
                            (std::f32::consts::TAU * n as f32 / 8.).sin()
                        } else {
                            0.
                        }
                    })
                    .collect(),
                ..Default::default()
            };
            h.annotate_voice(i * 20, 1, &mut a, &patches);
            assert_eq!(a.priority, crate::audio::Priority::Normal);
        }
        drop(h);
        assert_eq!(fs::read_dir(dir.join("42-primary")).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn holds_follow_only_current_one_way_audio_links_on_the_same_nac() {
        use super::super::patch::Command;
        let dir = temp();
        let band = Band {
            rate: 1000,
            center: 1,
            output: 8000,
        };
        let add = Command::tsbk(&[0x80, 0x90, 0, 7, 0, 8, 0, 0, 0, 0, 0, 0]).unwrap();
        let other = Command::tsbk(&[0x80, 0x90, 0, 7, 0, 9, 0, 0, 0, 0, 0, 0]).unwrap();
        let delete = Command::tsbk(&[0x81, 0x90, 0, 7, 0, 8, 0, 0, 0, 0, 0, 0]).unwrap();
        // Direct watch, temporary supergroup, and a direct member call.
        for (watch, air) in [(7, 7), (8, 7), (8, 8)] {
            let mut h =
                Capture::start(&dir, None, 42, "primary", band, &[(42, watch, Watch::Hold)])
                    .unwrap();
            let mut p = Patches::new(42, band.rate);
            p.apply(1, add, 0);
            p.apply(2, other, 0);
            let mut a = Audio {
                src: 4,
                group: air,
                tone_ids: [22; 4],
                samples: vec![0.; 640],
                ..Default::default()
            };
            for start in [0, 10000] {
                for step in 1..=6 {
                    let t = start + 80 * step;
                    h.advance(t, &p);
                    h.annotate_voice(t, 1, &mut a, &p);
                    assert_eq!(a.priority, crate::audio::Priority::Normal);
                }
                assert_eq!(h.advance(start + 1000, &p), start == 10000);
            }
            let groups = |h: &Capture, p: &Patches| {
                h.held(11000, p)
                    .into_iter()
                    .map(|v| v.0)
                    .collect::<Vec<_>>()
            };
            if air == 7 {
                assert_eq!(groups(&h, &p), [7, 8]);
                let held = h.held(11000, &p);
                assert_eq!((held[0].1, held[0].2), (held[1].1, held[1].2));
            } else {
                assert_eq!(groups(&h, &p), [8]);
            }
            p.apply(1, delete, 11000);
            h.advance(11000, &p);
            if watch == 8 && air == 7 {
                assert!(h.held(11000, &p).is_empty());
            } else {
                assert_eq!(groups(&h, &p), [air]);
            }
            assert!(h.held(34000, &p).is_empty());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn short_replay_flushes_only_triggered_site_without_audio() {
        let dir = temp();
        let band = Band {
            rate: 1000,
            center: 1,
            output: 8000,
        };
        for site in ["primary", "fallback"] {
            let mut h = Capture::start(&dir, None, 42, site, band, &[]).unwrap();
            let mut block = [0, 0, 0x80, 0, 1, 0, 7, 0, 0, 0, 0, 0];
            if site == "fallback" {
                block[0] |= 0x40;
            }
            h.block(1, 123, 1, block);
            let patches = Patches::new(42, band.rate);
            h.annotate_voice(
                2,
                1,
                &mut Audio {
                    group: 7,
                    samples: vec![0.; 800],
                    ..Default::default()
                },
                &patches,
            );
            h.advance(300, &patches);
        }
        let doc = saved(&dir.join("42-primary"));
        assert_eq!(doc["partial"], true);
        assert_eq!(doc["end_sample"], 300);
        assert_eq!(doc["records"][1]["ms"], 100);
        assert!(!doc.to_string().contains("samples"));
        assert_eq!(fs::read_dir(dir.join("42-fallback")).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn retention_ignores_unrelated_files() {
        let dir = temp();
        let h = History::new(42, "primary", 1000, dir.clone());
        for i in 0..KEEP + 5 {
            fs::write(
                dir.join(format!(
                    "p25-{}-{}.json",
                    1700000000000_u64 + i as u64,
                    Uuid::new_v4()
                )),
                [],
            )
            .unwrap();
        }
        fs::write(dir.join("p25-1-not-an-event.json"), []).unwrap();
        h.prune().unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), KEEP + 1);
        assert!(dir.join("p25-1-not-an-event.json").is_file());
        fs::remove_dir_all(dir).unwrap();
    }
}
