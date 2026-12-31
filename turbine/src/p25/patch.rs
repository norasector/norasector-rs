//! P25 group regroup commands. A supergroup carries the audio, and
//! member talkgroups are additional destinations, never additional grants.
use crate::Audio;
use std::{sync::mpsc, thread, time::Duration};

struct Status {
    links: Vec<(u16, u16)>,
    // Talkgroup, elapsed milliseconds, milliseconds until marker expires.
    held: Vec<(u32, u64, u64)>,
}

// A full replacement makes a lost delete self-healing. Keep the publisher
// separate from recording delivery and the local diagnostic history.
pub(super) struct Publisher {
    tx: mpsc::SyncSender<Status>,
    next: u64,
    interval: u64,
}

impl Publisher {
    pub fn new(server: &str, system: u32, site: &'static str, rate: u32) -> anyhow::Result<Self> {
        let url = format!("{}/api/patches", server.trim_end_matches('/'));
        let key = std::env::var("NORASECTOR_API_KEY")?;
        anyhow::ensure!(!key.is_empty(), "missing patch publisher key");
        let (tx, rx) = mpsc::sync_channel::<Status>(1);
        thread::Builder::new()
            .name("patch-status".into())
            .spawn(move || {
                for status in rx {
                    let mut snapshot =
                        serde_json::json!({"system_id":system,"site":site,"links":status.links});
                    if !status.held.is_empty() {
                        snapshot["air_held"] = serde_json::json!(status.held);
                    }
                    let body = snapshot.to_string();
                    if let Err(err) = crate::record::post_timeout(
                        &url,
                        "application/json",
                        &key,
                        body.as_bytes(),
                        Duration::from_secs(3),
                    ) {
                        eprintln!("P25 patch status update failed: {err}");
                    }
                }
            })?;
        eprintln!("P25 patch publisher system={system} site={site}");
        Ok(Self {
            tx,
            next: 0,
            interval: u64::from(rate) * 5,
        })
    }

    pub fn update(
        &mut self,
        now: u64,
        patches: &Patches,
        history: Option<&super::history::Capture>,
        marker: bool,
    ) {
        if now < self.next && patches.changes.is_empty() && !marker {
            return;
        }
        let links = patches
            .links
            .iter()
            .map(|l| (l.supergroup, l.member))
            .collect();
        let held = history.map(|h| h.held(now, patches)).unwrap_or_default();
        self.next = now
            + if self.tx.try_send(Status { links, held }).is_ok() {
                self.interval
            } else {
                self.interval / 5
            };
    }
}

// The largest complete single MAC structure fits in the 20-byte SACCH
// payload after the MAC header. Multiple announcements can build a larger set.
#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Serialize)]
pub(super) struct Command {
    add: bool,
    supergroup: u16,
    members: [u16; 7],
}

impl Command {
    // Input has already passed the TSBK or MAC CRC.
    fn parse(add: bool, supergroup: u16, addresses: &[u8]) -> Option<Self> {
        let (rest, tail) = addresses.as_chunks::<2>();
        let mut members = [0; 7];
        if !tail.is_empty() || rest.len() > members.len() || matches!(supergroup, 0 | 0xffff) {
            return None;
        }
        for (slot, pair) in members.iter_mut().zip(rest) {
            *slot = u16::from_be_bytes(*pair);
        }
        Some(Self {
            add,
            supergroup,
            members,
        })
    }

    fn motorola(add: bool, data: &[u8]) -> Option<Self> {
        let [hi, lo, members @ ..] = data else {
            return None;
        };
        Self::parse(add, u16::from_be_bytes([*hi, *lo]), members)
    }

    fn harris(data: &[u8]) -> Option<Self> {
        // GRG_EXENC_CMD. An individual request has a 24-bit radio
        // address in place of the algorithm and working talkgroup.
        let [options, hi, lo, _, _, algorithm, members @ ..] = data else {
            return None;
        };
        if options & 0x40 == 0 {
            return None;
        }
        let add = options & 0x20 != 0;
        if add && (*algorithm != 0x80 || members.is_empty()) {
            return None;
        }
        Self::parse(add, u16::from_be_bytes([*hi, *lo]), members)
    }

    pub fn tsbk(block: &[u8; 12]) -> Option<Self> {
        // Ignore the last-block bit, but never the protected bit.
        match (block[1], block[0] & 0x7f) {
            (0x90, op @ (0 | 1)) => Self::motorola(op == 0, &block[2..10]),
            (0xa4, 0x30) => Self::harris(&block[2..10]),
            _ => None,
        }
    }

    pub fn mac(msg: &[u8]) -> Option<Self> {
        let [op, mfid, len, data @ ..] = msg else {
            return None;
        };
        if usize::from(len & 0x3f) != msg.len() {
            return None;
        }
        match (*op, *mfid) {
            (0x81 | 0x89, 0x90) => Self::motorola(*op == 0x81, data),
            (0xb0, 0xa4) => Self::harris(data),
            _ => None,
        }
    }

    pub fn metric(&self) -> &'static str {
        if self.add {
            "patch_add"
        } else {
            "patch_delete"
        }
    }
}

#[derive(Clone, Copy, serde::Serialize)]
pub(super) struct Change {
    pub action: &'static str,
    pub nac: u16,
    pub supergroup: u16,
    pub member: u16,
}

struct Link {
    nac: u16,
    supergroup: u16,
    member: u16,
    expires: u64,
}

impl Link {
    // Only transitions, never periodic refreshes. Keep enough history to
    // explain a channel change without running full receiver debug logging.
    fn log(&self, system: u32, now: u64, action: &'static str, changes: &mut Vec<Change>) {
        changes.push(Change {
            action,
            nac: self.nac,
            supergroup: self.supergroup,
            member: self.member,
        });
        eprintln!(
            "P25 patch {action} system={system} nac={} supergroup={} member={} sample={now} unix_ms={}",
            self.nac,
            self.supergroup,
            self.member,
            time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000
        );
    }
}

// Owned by one site of one system. A member belongs to at most one
// supergroup per NAC. Periodic announcements refresh individual members.
pub(super) struct Patches {
    system: u32,
    ttl: u64,
    links: Vec<Link>,
    pub changes: Vec<Change>,
}

impl Patches {
    pub fn new(system: u32, rate: u32) -> Self {
        Self {
            system,
            ttl: u64::from(rate) * 20,
            links: vec![],
            changes: vec![],
        }
    }

    pub fn expire(&mut self, now: u64) {
        self.links.retain(|link| {
            if now >= link.expires {
                link.log(self.system, now, "expired", &mut self.changes);
                return false;
            }
            true
        });
    }

    pub fn apply(&mut self, nac: u16, cmd: Command, now: u64) {
        let Command {
            add,
            supergroup,
            members,
        } = cmd;
        if !add {
            // A delete naming the supergroup itself tears down the patch.
            let all = members.contains(&supergroup) || members == [0; 7];
            self.links.retain(|link| {
                let remove = link.nac == nac
                    && link.supergroup == supergroup
                    && (all || members.contains(&link.member));
                if remove {
                    link.log(self.system, now, "delete", &mut self.changes);
                }
                !remove
            });
            return;
        }
        for member in members {
            // Repeated group addresses and self-padding are common on air.
            if matches!(member, 0 | 0xffff) || member == supergroup {
                continue;
            }
            let expires = now + self.ttl;
            if let Some(link) = self
                .links
                .iter_mut()
                .find(|l| l.nac == nac && l.member == member)
            {
                link.expires = expires;
                if link.supergroup == supergroup {
                    continue;
                }
                link.log(self.system, now, "delete", &mut self.changes);
                link.supergroup = supergroup;
                link.log(self.system, now, "add", &mut self.changes);
            } else {
                let link = Link {
                    nac,
                    supergroup,
                    member,
                    expires,
                };
                link.log(self.system, now, "add", &mut self.changes);
                self.links.push(link);
            }
        }
    }

    pub fn snapshot(&self) -> Vec<(u16, u16, u16)> {
        self.links
            .iter()
            .map(|l| (l.nac, l.supergroup, l.member))
            .collect()
    }

    pub fn members(&self, nac: u16, group: u32) -> impl Iterator<Item = u32> + '_ {
        self.links
            .iter()
            .filter(move |l| l.nac == nac && u32::from(l.supergroup) == group)
            .map(|l| u32::from(l.member))
    }

    pub fn route(&self, nac: u16, audio: Audio, out: &mut Vec<Audio>) {
        // Keep the original first. Expand only the actual on-air group,
        // never recursively follow aliases or infer a patch from source IDs.
        let i = out.len();
        out.push(audio);
        for member in self.members(nac, out[i].group) {
            out.push(Audio {
                group: member,
                patch_from: Some(out[i].group),
                ..out[i].clone()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tsbk(op: u8, groups: [u16; 4]) -> Command {
        let mut block = [0; 12];
        block[0] = op | 0x80;
        block[1] = 0x90;
        block[2..10].copy_from_slice(&groups.map(u16::to_be_bytes).concat());
        Command::tsbk(&block).unwrap()
    }

    fn destinations(p: &Patches, nac: u16, group: u32) -> Vec<u32> {
        let mut out = vec![];
        p.route(
            nac,
            Audio {
                group,
                system: 42,
                emergency: true,
                src: 3,
                freq: 100,
                samples: vec![0.25, -0.25],
                patch_from: None,
                ..Default::default()
            },
            &mut out,
        );
        for a in &out {
            assert_eq!((a.system, a.src, a.freq), (42, 3, 100));
            assert!(a.emergency);
            assert_eq!(a.samples, [0.25, -0.25]);
            assert_eq!(a.patch_from, (a.group != group).then_some(group));
        }
        out.iter().map(|a| a.group).collect()
    }

    #[test]
    fn publishes_membership_changes_and_periodic_replacements() {
        let (tx, rx) = mpsc::sync_channel(2);
        let mut publisher = Publisher {
            tx,
            next: 0,
            interval: 5000,
        };
        let mut p = Patches::new(42, 1000);
        p.apply(1, tsbk(0, [10, 11, 11, 10]), 1);
        publisher.update(1, &p, None, false);
        assert_eq!(rx.try_recv().unwrap().links, [(10, 11)]);
        p.changes.clear();
        publisher.update(2, &p, None, false);
        assert!(rx.try_recv().is_err());
        publisher.update(5001, &p, None, false);
        assert_eq!(rx.try_recv().unwrap().links, [(10, 11)]);
        p.apply(1, tsbk(1, [10, 10, 0, 0]), 5002);
        publisher.update(5002, &p, None, false);
        assert!(rx.try_recv().unwrap().links.is_empty());
    }
    #[test]
    fn multi_block_membership_duplicate_padding_and_teardown() {
        let mut p = Patches::new(42, 1000);
        for _ in 0..3 {
            p.apply(1, tsbk(0, [10, 11, 11, 10]), 20);
            p.apply(1, tsbk(0, [10, 12, 13, 14]), 21);
            p.apply(1, tsbk(0, [10, 0, 10, 0xffff]), 22);
        }
        assert_eq!(destinations(&p, 1, 10), [10, 11, 12, 13, 14]);
        assert_eq!(destinations(&p, 1, 12), [12]);
        assert_eq!(destinations(&p, 2, 10), [10]);
        p.apply(1, tsbk(1, [10, 11, 13, 0]), 30);
        assert_eq!(destinations(&p, 1, 10), [10, 12, 14]);
        p.apply(1, tsbk(1, [10, 10, 0, 0]), 31);
        assert_eq!(destinations(&p, 1, 10), [10]);
    }

    #[test]
    fn individual_expiry_moves_and_late_deletes() {
        let mut p = Patches::new(42, 12_000_000);
        p.apply(1, tsbk(0, [10, 11, 12, 13]), 0);
        p.apply(1, tsbk(0, [10, 11, 0, 0]), 50);
        p.apply(1, tsbk(0, [20, 12, 12, 0]), 60);
        p.apply(1, tsbk(1, [10, 12, 0, 0]), 61);
        p.expire(239_999_999);
        assert_eq!(destinations(&p, 1, 10), [10, 11, 13]);
        p.expire(240_000_000);
        assert_eq!(destinations(&p, 1, 10), [10, 11]);
        assert_eq!(destinations(&p, 1, 20), [20, 12]);
        p.expire(240_000_060);
        assert!(p.links.is_empty());
    }

    #[test]
    fn harris_group_requests_exclude_unit_and_encrypted_activations() {
        let mut block = [0xb0, 0xa4, 0x61, 0, 10, 0, 0, 0x80, 0, 11, 0, 0];
        assert_eq!(Command::tsbk(&block), Some(tsbk(0, [10, 11, 0, 0])));
        block[2] = 0x41;
        assert_eq!(Command::tsbk(&block), Some(tsbk(1, [10, 11, 0, 0])));
        block[2] = 0x21;
        assert!(Command::tsbk(&block).is_none());
        block[2] = 0x61;
        block[7] = 0x84;
        assert!(Command::tsbk(&block).is_none());
        let add = [0xb0, 0xa4, 13, 0x61, 0, 10, 0, 0, 0x80, 0, 11, 0, 12];
        assert_eq!(Command::mac(&add), Some(tsbk(0, [10, 11, 12, 0])));
    }

    #[test]
    fn only_valid_regroup_structures_can_change_routes() {
        let mut block = [0x80, 0x90, 0, 10, 0, 11, 0, 12, 0, 0, 0, 0];
        assert_eq!(
            Command::tsbk(&block),
            Command::mac(&[0x81, 0x90, 9, 0, 10, 0, 11, 0, 12])
        );
        for (op, mfid) in [(0xc0, 0x90), (0x81, 0), (2, 0x90), (0, 0), (0, 0xa4)] {
            block[0] = op;
            block[1] = mfid;
            assert!(Command::tsbk(&block).is_none());
        }
        for bytes in [
            &[0x81, 0x90, 7, 0, 10, 0][..],
            &[0x89, 0x90, 6, 0, 10, 0],
            &[0x81, 0x90, 7, 0, 0, 0, 11],
            &[0x81, 0x90, 7, 255, 255, 0, 11],
            &[0x81, 0xa4, 7, 0, 10, 0, 11],
            &[0x81, 0x90, 0],
        ] {
            assert!(Command::mac(bytes).is_none());
        }
    }
}
