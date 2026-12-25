mod control;
mod fec;
mod frame;
mod modem;
mod sites;
mod tdma;
mod vocoder;

use crate::{
    Audio, RadioSystem,
    config::{Band, System},
};
use control::{Control, Plan};
use modem::Modem;
use rayon::prelude::*;

const ROTATE: [[u8; 4]; 4] = [[0, 1, 2, 3], [1, 3, 0, 2], [3, 2, 1, 0], [2, 0, 3, 1]];
#[derive(Default, Clone, Copy)]
struct Grant {
    system: u32,
    group: u32,
    src: u32,
    freq: i64,
    network: u64,
    slot: usize,
    encrypted: bool,
}

enum Decoder {
    Fdma(Box<frame::Fdma>),
    Tdma(Box<tdma::Tdma>),
}
struct Carrier {
    freq: i64,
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

pub fn receiver(
    band: Band,
    sys: &System,
    metrics: crate::metrics::Metrics,
) -> Box<dyn RadioSystem> {
    let primary = Receiver::new(band, sys.id, &sys.control_freqs, metrics.clone());
    if sys.fallback_control_freqs.is_empty() {
        Box::new(primary)
    } else {
        let fallback = Receiver::new(band, sys.id, &sys.fallback_control_freqs, metrics);
        Box::new(sites::Pair::new(primary, fallback))
    }
}

struct Receiver {
    metrics: crate::metrics::Metrics,
    band: Band,
    id: u32,
    now: u64,
    controls: Vec<Control>,
    plan: Plan,
    grants: Vec<Grant>,
    voice: Vec<Carrier>,
    blocks: u64,
    assignments: u64,
}
impl Receiver {
    fn new(band: Band, id: u32, controls: &[i64], metrics: crate::metrics::Metrics) -> Self {
        Self {
            band,
            id,
            metrics,
            now: 0,
            controls: controls.iter().map(|&f| Control::new(band, f)).collect(),
            plan: Plan::default(),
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
        if c.network != g.network {
            *c = Carrier::new(b, g);
        }
        let slot = g.slot;
        let old = c.grants[slot];
        if old.group == g.group && g.src == 0 && self.now < c.expires[slot] {
            g.src = old.src;
            g.encrypted |= old.encrypted;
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
        for c in &mut self.controls {
            for (nac, block) in c.blocks.drain(..) {
                self.blocks += 1;
                if let Some(field) = control::metric(block) {
                    self.metrics
                        .point(|| format!("p25.packet.processed,type=p25 {field}=1i"));
                }
                self.plan.update(self.id, nac, block, &mut self.grants);
            }
        }
        for v in voice {
            if !v.audio.is_empty() {
                debug!(
                    "P25 audio batch frequency={} sample={now} expires={:?}",
                    v.freq, v.expires
                );
            }
            out.append(&mut v.audio);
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
