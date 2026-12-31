use super::{Grant, ROTATE, fec, vocoder::Synth};
use crate::{Audio, Resampler};

#[derive(Default)]
pub struct Framer {
    window: [u64; 4],
    rotation: usize,
    pos: usize,
    nid: Option<(u16, u8)>,
    blocks: usize,
    data: Vec<u8>,
}
impl Framer {
    pub fn receive(&mut self, dibits: &[u8], mut deliver: impl FnMut(u16, u8, &[u8]) -> bool) {
        for &x in dibits {
            let mut sync = false;
            for (i, w) in self.window.iter_mut().enumerate() {
                *w = (*w << 2 | ROTATE[i][x as usize] as u64) & 0xffffffffffff;
                if (*w ^ 0x5575f5ff77ff).count_ones() <= 4 {
                    self.rotation = i;
                    sync = true;
                }
            }
            if sync {
                self.pos = 24;
                self.data.clear();
                self.blocks = 0;
                self.nid = None;
                continue;
            }
            if self.pos == 0 {
                continue;
            }
            self.pos += 1;
            // Every 36th dibit is status, including one within the NID.
            if !self.pos.is_multiple_of(36) {
                self.data.push(ROTATE[self.rotation][x as usize]);
            }
            let Some((nac, duid)) = self.nid else {
                if self.data.len() == 32 {
                    self.nid = fec::nid(&self.data);
                    self.data.clear();
                    if !matches!(self.nid, Some((_, 5 | 7 | 10))) {
                        self.pos = 0;
                    }
                }
                continue;
            };
            if duid == 7 && self.data.len() == 98 {
                self.blocks += 1;
                if deliver(nac, duid, &self.data) || self.blocks == 3 {
                    self.pos = 0;
                }
                self.data.clear();
            } else if duid != 7 && self.pos == 864 {
                deliver(nac, duid, &self.data);
                self.pos = 0;
            }
        }
    }
}

#[derive(Default)]
pub struct Fdma {
    frames: Framer,
    synth: Synth,
    filter: Resampler,
    group: u32,
    source: u32,
    emergency: bool,
}
impl Fdma {
    pub fn receive(&mut self, dibits: &[u8], g: Grant, rate: usize, out: &mut Vec<Audio>) {
        if self.group != g.group || (g.src != 0 && g.src != self.source) {
            self.emergency = false;
            self.source = g.src;
        }
        self.group = g.group;
        self.frames.receive(dibits, |_, duid, data| {
            if !matches!(duid, 5 | 10) {
                return true;
            }
            let Some((group, source, emergency)) = fec::clear_voice(duid, data) else {
                debug!("P25 encrypted or unverifiable voice frequency={}", g.freq);
                return true;
            };
            if group != 0 {
                self.group = group;
                self.source = source;
                self.emergency = emergency;
            }
            let mut pcm = [0.; 1440];
            // Two initial codewords, then six LC fragments and one LSD field.
            for (chunk, start) in pcm
                .as_chunks_mut::<160>()
                .0
                .iter_mut()
                .zip([0, 72, 164, 256, 348, 440, 532, 624, 712])
            {
                if let Some(bits) = fec::imbe(&data[start..start + 72]) {
                    chunk.copy_from_slice(&self.synth.imbe(&bits));
                }
            }
            let samples = self.filter.convert(&pcm, rate);
            debug!(
                "P25 voice decoded frequency={} samples={}",
                g.freq,
                samples.len()
            );
            // Match the grant again before forwarding an LDU. Never
            // label a stale in-band talkgroup with a new assignment.
            if self.group != g.group {
                return true;
            }
            out.push(Audio {
                system: g.system,
                group: self.group,
                patch_from: None,
                emergency: self.emergency || g.emergency.unwrap_or(false),
                src: if self.source == 0 { g.src } else { self.source },
                freq: g.freq,
                samples,
                ..Default::default()
            });
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bch_and_status_symbols() {
        let frame: Vec<u8> = include_str!("../../tests/data/p25.dibits")
            .lines()
            .next()
            .unwrap()
            .bytes()
            .map(|v| v - 48)
            .collect();
        for count in 0..=5 {
            let mut raw = frame.clone();
            for v in &mut raw[24..24 + count] {
                *v ^= 1;
            }
            raw[85] ^= 1;
            let mut blocks = 0;
            let mut f = Framer::default();
            for chunk in raw.chunks(7) {
                f.receive(chunk, |nac, duid, data| {
                    assert_eq!((nac, duid), (0x3ab, 7));
                    let b = fec::tsbk(data).unwrap();
                    blocks += 1;
                    b[0] & 128 != 0
                });
            }
            assert_eq!(blocks, if count <= 4 { 2 } else { 0 });
        }
    }
    #[test]
    fn clear_and_encrypted_ldu() {
        for (i, raw) in include_str!("../../tests/data/ldu.dibits")
            .lines()
            .enumerate()
        {
            let mut data = [0u8; 784];
            for (j, v) in raw.bytes().enumerate() {
                data[144 + 92 * (j / 20) + j % 20] = v - 48;
            }
            data[144] ^= 3;
            let result = fec::clear_voice(if i % 2 == 0 { 5 } else { 10 }, &data);
            assert_eq!(
                result,
                match i {
                    0 => Some((0x1234, 0xabcdef, false)),
                    1 => Some((0, 0, false)),
                    _ => None,
                }
            );
        }
    }
}
