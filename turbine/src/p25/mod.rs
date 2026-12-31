mod control;
mod fec;
mod frame;
mod history;
#[cfg(feature = "m1")]
#[path = "../../m1/bridge.rs"]
mod m1;
#[cfg(any(test, not(feature = "m1")))]
mod modem;
mod patch;
mod sites;
mod tdma;
mod vocoder;

use crate::{
    Audio, RadioSystem,
    config::{Band, System},
};
use control::{Control, Plan};
#[cfg(feature = "m1")]
use m1::Modem;
#[cfg(not(feature = "m1"))]
use modem::Modem;
use rayon::prelude::*;

const ROTATE: [[u8; 4]; 4] = [[0, 1, 2, 3], [1, 3, 0, 2], [3, 2, 1, 0], [2, 0, 3, 1]];
#[derive(Default, Clone, Copy, serde::Serialize)]
struct Grant {
    system: u32,
    nac: u16,
    group: u32,
    src: u32,
    freq: i64,
    network: u64,
    slot: usize,
    encrypted: bool,
    emergency: Option<bool>,
}

enum Decoder {
    Fdma(Box<frame::Fdma>),
    Tdma(Box<tdma::Tdma>),
}
struct Carrier {
    freq: i64,
    nac: u16,
    network: u64,
    modem: Modem,
    decoder: Decoder,
    grants: [Grant; 2],
    expires: [u64; 2],
    audio: Vec<Audio>,
}
impl Carrier {
    fn new(b: Band, g: Grant) -> Self {
        let tdma = g.network != 0;
        let decoder = if tdma {
            Decoder::Tdma(Box::new(tdma::Tdma::new(g.network)))
        } else {
            Decoder::Fdma(Box::default())
        };
        Self {
            freq: g.freq,
            nac: g.nac,
            network: g.network,
            modem: Modem::new(b.rate, g.freq - b.center, tdma),
            decoder,
            grants: Default::default(),
            expires: [0; 2],
            audio: vec![],
        }
    }
    fn active(&self) -> bool {
        self.grants.iter().any(|g| g.group != 0 && !g.encrypted)
    }
    fn process(&mut self, iq: &[u8], rate: usize) {
        if !self.active() {
            return;
        }
        let d = self.modem.process(iq);
        match &mut self.decoder {
            Decoder::Fdma(a) => a.receive(d, self.grants[0], rate, &mut self.audio),
            Decoder::Tdma(a) => a.receive(d, self.grants, rate, &mut self.audio),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    Dispatch,
    Hold,
}

pub fn receiver(
    band: Band,
    sys: &System,
    metrics: crate::metrics::Metrics,
    history: Option<&std::path::Path>,
    signals: Option<&std::path::Path>,
    tones: &[(u32, u16, Watch)],
    patch_server: Option<&str>,
) -> anyhow::Result<Box<dyn RadioSystem>> {
    let site = |controls: &[i64], role| -> anyhow::Result<Receiver> {
        let mut r = Receiver::new(band, sys.id, controls, metrics.clone());
        if let Some(path) = history {
            r.history = Some(history::Capture::start(
                path, signals, sys.id, role, band, tones,
            )?);
        }
        if let Some(server) = patch_server {
            r.publisher = Some(patch::Publisher::new(server, sys.id, role, band.rate)?);
        }
        Ok(r)
    };
    let primary = site(&sys.control_freqs, "primary")?;
    if sys.fallback_control_freqs.is_empty() {
        Ok(Box::new(primary))
    } else {
        let fallback = site(&sys.fallback_control_freqs, "fallback")?;
        Ok(Box::new(sites::Pair::new(primary, fallback)))
    }
}

struct Receiver {
    #[cfg(feature = "channelizer")]
    bank: m1::Bank,
    metrics: crate::metrics::Metrics,
    band: Band,
    id: u32,
    now: u64,
    controls: Vec<Control>,
    plan: Plan,
    patches: patch::Patches,
    history: Option<history::Capture>,
    publisher: Option<patch::Publisher>,
    grants: Vec<Grant>,
    voice: Vec<Carrier>,
    blocks: u64,
    assignments: u64,
}
impl Receiver {
    fn new(band: Band, id: u32, controls: &[i64], metrics: crate::metrics::Metrics) -> Self {
        Self {
            #[cfg(feature = "channelizer")]
            bank: m1::Bank::default(),
            band,
            id,
            metrics,
            now: 0,
            controls: controls.iter().map(|&f| Control::new(band, f)).collect(),
            plan: Plan::default(),
            patches: patch::Patches::new(id, band.rate),
            history: None,
            publisher: None,
            grants: vec![],
            voice: vec![],
            blocks: 0,
            assignments: 0,
        }
    }
    fn assign(&mut self, mut g: Grant) {
        let b = self.band;
        if !b.contains(g.freq) {
            return;
        }
        let tdma = g.network != 0;
        if !tdma {
            self.voice
                .retain(|c| c.network != 0 || c.freq == g.freq || c.grants[0].group != g.group);
        }
        let i = match self
            .voice
            .iter()
            .position(|c| c.freq == g.freq && (c.network != 0) == tdma)
        {
            Some(i) => i,
            None => {
                self.voice.push(Carrier::new(b, g));
                self.voice.len() - 1
            }
        };
        let c = &mut self.voice[i];
        if c.network != g.network || c.nac != g.nac {
            *c = Carrier::new(b, g);
        }
        let slot = g.slot;
        let old = c.grants[slot];
        if old.group == g.group && g.src == 0 && self.now < c.expires[slot] {
            g.src = old.src;
            g.encrypted |= old.encrypted;
            g.emergency = g.emergency.or(old.emergency);
        }
        if g.emergency == Some(true) && (old.group != g.group || old.emergency != Some(true)) {
            eprintln!(
                "P25 emergency grant system={} nac={} tgid={} sample={} patch_members={:?} unix_ms={}",
                self.id,
                g.nac,
                g.group,
                self.now,
                self.patches.members(g.nac, g.group).collect::<Vec<_>>(),
                time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000
            );
            self.metrics.point(|| {
                format!(
                    "p25.emergency,system_id={},tgid={} grants=1i",
                    self.id, g.group
                )
            });
        }
        if !g.encrypted && !c.active() && c.expires != [0; 2] {
            // Reacquire clock after a gap while retaining muted-slot metadata.
            let grants = c.grants;
            let expires = c.expires;
            *c = Carrier::new(b, g);
            c.grants = grants;
            c.expires = expires;
        }
        c.grants[slot] = g;
        c.expires[slot] = self.now + b.rate as u64 * if tdma { 2 } else { 3 };
    }
}
impl RadioSystem for Receiver {
    fn process(&mut self, iq: &[u8], out: &mut Vec<Audio>, parallel: bool) {
        let last = self.now;
        let b = self.band;
        self.now += iq.len() as u64 / 2;
        let now = self.now;
        let locked = self
            .controls
            .iter()
            .rposition(|c| c.last_valid != 0 && last - c.last_valid < b.rate as u64);
        self.voice.retain_mut(|c| {
            for i in 0..2 {
                // A grant is observed when the USB transfer completes. Test
                // expiry at the same edge of every subsequent transfer.
                if c.expires[i] <= now {
                    c.grants[i] = Grant::default();
                }
            }
            c.expires.iter().any(|&t| t > now)
        });
        // Process the same grant snapshot in both modes. Waking the worker
        // pool for every small transfer costs more CPU than decoding inline.
        let controls = match locked {
            Some(i) => &mut self.controls[i..=i],
            None => &mut self.controls[..],
        };
        let voice = &mut self.voice;
        #[cfg(feature = "channelizer")]
        self.bank.prepare(
            iq,
            controls.iter_mut().map(|c| &mut c.modem).chain(
                voice
                    .iter_mut()
                    .filter(|v| v.active())
                    .map(|v| &mut v.modem),
            ),
        );
        if parallel && (controls.len() > 1 || voice.iter().any(Carrier::active)) {
            rayon::join(
                || controls.par_iter_mut().for_each(|c| c.process(iq, now)),
                || voice.par_iter_mut().for_each(|v| v.process(iq, b.output)),
            );
        } else {
            for c in controls {
                c.process(iq, now);
            }
            for v in voice.iter_mut() {
                v.process(iq, b.output);
            }
        }
        self.patches.expire(now);
        for c in &mut self.controls {
            for (nac, block) in c.blocks.drain(..) {
                self.blocks += 1;
                if let Some(h) = &mut self.history {
                    h.block(now, c.freq, nac, block);
                }
                if let Some(cmd) = patch::Command::tsbk(&block) {
                    if let Some(h) = &mut self.history {
                        h.regroup(now, nac, "control", cmd);
                    }
                    self.metrics
                        .point(|| format!("p25.packet.processed,type=p25 {}=1i", cmd.metric()));
                    self.patches.apply(nac, cmd, now);
                    continue;
                }
                if let Some(field) = control::metric(block) {
                    self.metrics
                        .point(|| format!("p25.packet.processed,type=p25 {field}=1i"));
                }
                self.plan.update(self.id, nac, block, &mut self.grants);
            }
        }
        // Process CRC-checked associated signaling after the workers join,
        // before routing either slot. Both sites expand before site selection.
        for v in voice.iter_mut() {
            if let Decoder::Tdma(d) = &mut v.decoder {
                for (group, fast, data) in d.signaling.drain(..) {
                    if let Some(h) = &mut self.history {
                        h.signaling(now, v.nac, group, fast, data);
                    }
                }
                for command in d.patches.drain(..) {
                    if let Some(h) = &mut self.history {
                        h.regroup(now, v.nac, "mac", command);
                    }
                    self.patches.apply(v.nac, command, now);
                }
            }
        }
        let marker = self
            .history
            .as_mut()
            .is_some_and(|h| h.advance(now, &self.patches));
        if let Some(publisher) = &mut self.publisher {
            publisher.update(now, &self.patches, self.history.as_ref(), marker);
        }
        if let Some(h) = &mut self.history {
            h.status(now, &self.patches, marker);
            for &g in &self.grants {
                h.grant(now, g);
            }
            for change in self.patches.changes.drain(..) {
                h.patch(now, change);
            }
        } else {
            self.patches.changes.clear();
        }
        for v in voice {
            if !v.audio.is_empty() {
                debug!(
                    "P25 audio batch frequency={} sample={now} expires={:?}",
                    v.freq, v.expires
                );
            }
            for mut audio in v.audio.drain(..) {
                if let Some(h) = &mut self.history {
                    h.annotate_voice(now, v.nac, &mut audio, &self.patches);
                }
                self.patches.route(v.nac, audio, out);
            }
        }
        self.assignments += self.grants.len() as u64;
        for i in 0..self.grants.len() {
            self.assign(self.grants[i]);
        }
        self.grants.clear();
    }
    fn report(&self) {
        eprintln!(
            "system={} blocks={} grants={}",
            self.id, self.blocks, self.assignments
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rx() -> Receiver {
        let band = Band {
            center: 772000000,
            rate: 12000000,
            output: 24000,
        };
        Receiver::new(band, 2508, &[774031250], Default::default())
    }
    #[test]
    fn muted_grants_survive_updates_and_share_a_carrier() {
        let mut receiver = rx();
        let mut g = Grant {
            system: 2508,
            freq: 769218750,
            group: 100,
            src: 123,
            network: 0xbee003ab3a7,
            encrypted: true,
            ..Default::default()
        };
        receiver.assign(g);
        g.src = 0;
        g.encrypted = false;
        receiver.assign(g);
        assert!(!receiver.voice[0].active());
        g.slot = 1;
        g.group = 101;
        receiver.assign(g);
        assert_eq!(receiver.voice.len(), 1);
        let c = &receiver.voice[0];
        assert!(c.active() && c.grants[0].encrypted);
        assert_eq!(c.grants[0].src, 123);
        assert_eq!(c.grants[1].group, 101);
    }
    #[test]
    fn temporary_announcement_routes_only_while_signaled() {
        let mut r = rx();
        let mut out = vec![];
        let nac = 0x3a7;
        for block in [
            [0x3b, 0, 0, 0xbe, 0xe0, 3, 0xab, 0, 0, 0, 0, 0],
            // A TDMA channel in the test receiver's capture.
            [0x33, 0, 0x23, 0, 0, 100, 9, 0x2b, 0xd, 0, 0, 0],
            [0x80, 0x90, 0, 100, 0, 101, 0, 102, 0, 103, 0, 0],
            [0x82, 0x90, 0x80, 32, 0, 0, 100, 1, 2, 3, 0, 0],
        ] {
            r.controls[0].blocks.push((nac, block));
        }
        r.process(&[0; 2], &mut out, false);
        assert_eq!(r.voice.len(), 1);
        let grant = r.voice[0].grants[0];
        assert_eq!(grant.emergency, Some(true));
        assert_eq!(grant.group, 100);
        let audio = Audio {
            system: grant.system,
            group: grant.group,
            src: grant.src,
            emergency: true,
            samples: vec![1.0],
            ..Default::default()
        };
        r.voice[0].audio.push(audio.clone());
        r.process(&[0; 2], &mut out, true);
        assert_eq!(
            out.drain(..).map(|a| a.group).collect::<Vec<_>>(),
            [100, 101, 102, 103]
        );
        r.controls[0]
            .blocks
            .push((nac, [0x81, 0x90, 0, 100, 0, 100, 0, 0, 0, 0, 0, 0]));
        r.voice[0].audio.push(audio);
        r.process(&[0; 2], &mut out, false);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].group, 100);
        assert!(out[0].emergency);
    }
    #[test]
    fn emergency_flag_survives_grant_updates_without_creating_a_patch() {
        let mut r = rx();
        let grant = Grant {
            system: 2508,
            group: 100,
            src: 7,
            freq: 769218750,
            network: 1,
            emergency: Some(true),
            ..Default::default()
        };
        r.assign(grant);
        r.assign(Grant {
            src: 0,
            emergency: None,
            ..grant
        });
        assert_eq!(r.voice[0].grants[0].emergency, Some(true));
        assert_eq!(r.patches.members(0, 100).count(), 0);
        r.assign(Grant {
            src: 8,
            emergency: Some(false),
            ..grant
        });
        assert_eq!(r.voice[0].grants[0].emergency, Some(false));
    }
    #[test]
    fn expiry_uses_transfer_end_and_sample_count() {
        let mut receiver = rx();
        let g = Grant {
            system: 2508,
            freq: 769218750,
            group: 100,
            src: 123,
            network: 1,
            ..Default::default()
        };
        receiver.assign(g);
        receiver.now = 23999998;
        let mut audio = vec![];
        receiver.process(&[0; 2], &mut audio, false);
        assert_eq!(receiver.voice.len(), 1);
        receiver.process(&[0; 2], &mut audio, true);
        assert!(receiver.voice.is_empty());
    }
}
