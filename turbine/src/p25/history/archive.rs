//! Local, bounded journal on the existing history worker. Every append is
//! an independent gzip member, so readers never wait for segment rotation.
use super::{Record, Uuid};
use anyhow::{Result, ensure};
use flate2::{Compression, write::GzEncoder};
use nix::sys::statvfs::statvfs;
use serde::Serialize;
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const BUCKET: i64 = 15 * 60 * 1000;
const RETAIN: i64 = 30 * 24 * 60 * 60 * 1000;
const LIMIT: u64 = 8 << 30;
const RESERVE: u64 = 5 << 30;

#[derive(Serialize)]
struct Batch {
    version: u8,
    system: u32,
    site: &'static str,
    session: String,
    sample_rate: u32,
    sequence: u64,
    queue_drops: u64,
    write_drops: u64,
    records: Vec<Record>,
}

pub(super) struct Archive {
    dir: PathBuf,
    bucket: i64,
    current: Option<PathBuf>,
    bytes: u64,
    dropped: u64,
    failures: u64,
    batch: Batch,
}

impl Archive {
    pub fn open(root: &Path, system: u32, site: &'static str, sample_rate: u32) -> Result<Self> {
        let dir = root.join(format!("{system}-{site}"));
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        eprintln!(
            "P25 signal history system={system} site={site} path={}",
            dir.display()
        );
        Ok(Self {
            dir,
            bucket: 0,
            current: None,
            bytes: 0,
            dropped: 0,
            failures: 0,
            batch: Batch {
                version: 1,
                system,
                site,
                session: Uuid::new_v4().to_string(),
                sample_rate,
                sequence: 0,
                queue_drops: 0,
                write_drops: 0,
                records: vec![],
            },
        })
    }

    pub fn push(&mut self, r: &Record) {
        let bucket = r.unix_ms.div_euclid(BUCKET) * BUCKET;
        if bucket != self.bucket {
            self.flush();
            self.current = None;
            self.bucket = bucket;
        }
        self.batch.queue_drops += r.dropped.saturating_sub(self.dropped);
        self.dropped = r.dropped;
        let records = &mut self.batch.records;
        records.push(r.clone());
        if records.len() >= 2048 || r.unix_ms.abs_diff(records[0].unix_ms) >= 3000 {
            self.flush();
        }
    }

    pub fn flush(&mut self) {
        if self.batch.records.is_empty() {
            return;
        }
        match self.write() {
            Ok(()) => {
                self.batch.queue_drops = 0;
                self.batch.write_drops = 0;
                self.failures = 0;
            }
            Err(e) => {
                // Never append behind a potentially torn gzip member.
                self.current = None;
                self.batch.write_drops += self.batch.records.len() as u64;
                self.failures += 1;
                if self.failures.is_power_of_two() {
                    eprintln!(
                        "P25 signal history write failed batches={} lost={} error={e:#}",
                        self.failures, self.batch.write_drops
                    );
                }
            }
        }
        self.batch.sequence += 1;
        self.batch.records.clear();
    }

    fn write(&mut self) -> Result<()> {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
        serde_json::to_writer(&mut gzip, &self.batch)?;
        gzip.write_all(b"\n")?;
        let bytes = gzip.finish()?;
        let len = bytes.len() as u64;
        let disk = statvfs(&self.dir)?;
        let free = u128::from(disk.blocks_available()) * u128::from(disk.fragment_size());
        ensure!(
            free >= u128::from(RESERVE + len),
            "preserving 5 GiB of free space"
        );
        let new_file = self.current.is_none();
        if new_file || self.bytes + len > LIMIT {
            self.prune(LIMIT - len)?;
        }
        let path = self.current.get_or_insert_with(|| {
            self.dir.join(format!(
                "signals-{}-{}.jsonl.gz",
                self.bucket,
                Uuid::new_v4()
            ))
        });
        OpenOptions::new()
            .append(true)
            .create_new(new_file)
            .mode(0o600)
            .custom_flags(nix::libc::O_NOFOLLOW)
            .open(&*path)?
            .write_all(&bytes)?;
        self.bytes += len;
        if new_file {
            eprintln!(
                "P25 signal segment system={} site={} bucket={} archive_bytes={}",
                self.batch.system, self.batch.site, self.bucket, self.bytes
            );
        }
        Ok(())
    }

    fn prune(&mut self, limit: u64) -> Result<()> {
        let mut files = vec![];
        let mut total = 0;
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some((stamp, id)) = name
                .to_str()
                .and_then(|n| n.strip_prefix("signals-"))
                .and_then(|n| n.strip_suffix(".jsonl.gz"))
                .and_then(|n| n.split_once('-'))
                && let Ok(bucket) = stamp.parse::<i64>()
                && bucket % BUCKET == 0
                && Uuid::parse_str(id).is_ok()
                && entry.file_type()?.is_file()
            {
                let size = entry.metadata()?.len();
                total += size;
                files.push((bucket, entry.path(), size));
            }
        }
        files.sort_unstable();
        for (bucket, path, size) in files {
            if bucket > self.bucket - RETAIN && total <= limit {
                break;
            }
            if Some(&path) != self.current.as_ref() {
                fs::remove_file(path)?;
                total -= size;
            }
        }
        ensure!(total <= limit, "signal archive size limit reached");
        self.bytes = total;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Capture, Event,
        tests::{row, temp},
    };
    use super::*;
    use crate::config::Band;
    use flate2::read::MultiGzDecoder;
    use serde_json::Value;
    use std::{
        io::Read,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn read(path: &Path) -> Vec<Value> {
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let mut lines = String::new();
        MultiGzDecoder::new(fs::File::open(path).unwrap())
            .read_to_string(&mut lines)
            .unwrap();
        lines
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn journals_unwatched_mac_without_trigger_and_flushes_on_shutdown() {
        let root = temp();
        let band = Band {
            rate: 1000,
            center: 1,
            output: 8000,
        };
        let mut c =
            Capture::start(&root.join("events"), Some(&root), 42, "primary", band, &[]).unwrap();
        c.signaling(1, 1, 777, false, [1; 21]);
        c.advance(10, &crate::p25::patch::Patches::new(42, band.rate));
        drop(c);
        let dir = root.join("42-primary");
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        let path = fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
        let batch = &read(&path)[0];
        assert_eq!(batch["records"].as_array().unwrap().len(), 1);
        assert_eq!(batch["records"][0]["group"], 777);
        assert_eq!(batch["records"][0]["kind"], "mac");
        assert_eq!(
            fs::read_dir(root.join("events/42-primary"))
                .unwrap()
                .count(),
            0
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn live_members_rotation_failure_and_recovery_are_visible() {
        let root = temp();
        let mut a = Archive::open(&root, 42, "primary", 1000).unwrap();
        let status = Event::Status {
            links: vec![],
            held: vec![(7, 12000, 21000)],
        };
        a.push(&row(0, status.clone()));
        a.push(&row(3000, status.clone()));
        let path = a.current.clone().unwrap();
        assert_eq!(read(&path)[0]["records"][0]["held"][0][0], 7);
        a.push(&row(4000, status.clone()));
        a.push(&row(BUCKET as u64, status.clone()));
        let batches = read(&path);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[1]["sequence"], 1);
        let dir = a.dir.clone();
        a.dir = root.join("missing");
        a.flush();
        a.dir = dir;
        let mut r = row(BUCKET as u64 + 1000, status);
        r.dropped = 2;
        a.push(&r);
        a.flush();
        assert_ne!(a.current.as_ref(), Some(&path));
        let batch = &read(a.current.as_ref().unwrap())[0];
        assert_eq!(batch["session"], batches[0]["session"]);
        assert_eq!(batch["sequence"], 3);
        assert_eq!(batch["queue_drops"], 2);
        assert_eq!(batch["write_drops"], 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn age_and_size_only_rotate_managed_segments() {
        let root = temp();
        let mut a = Archive::open(&root, 42, "primary", 1000).unwrap();
        a.bucket = RETAIN + 5 * BUCKET;
        let file = |t| {
            a.dir
                .join(format!("signals-{t}-{}.jsonl.gz", Uuid::new_v4()))
        };
        let (old, mid, new) = (file(BUCKET), file(RETAIN), file(RETAIN + BUCKET));
        let unrelated = a.dir.join("signals-0-other.jsonl.gz");
        let link = file(0);
        for path in [&old, &mid, &new, &unrelated] {
            fs::write(path, b"1234").unwrap();
        }
        symlink(&unrelated, &link).unwrap();
        a.prune(16).unwrap();
        assert!(!old.exists() && mid.exists());
        a.prune(4).unwrap();
        assert!(!mid.exists() && new.exists() && unrelated.exists() && link.is_symlink());
        fs::remove_dir_all(root).unwrap();
    }
}
