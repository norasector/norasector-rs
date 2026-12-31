// P25 Phase II burst layout and tables adapted from OP25
// Copyright 2013, 2014 Max H. Parke KA1RBI, GPL-3.0-or-later.

#[rustfmt::skip]
const ISCH:[u64;128]=[
	0x184229d461, 0x18761451f6, 0x181ae27e2f, 0x182edffbb8, 0x18df8a7510, 0x18ebb7f087, 0x188741df5e, 0x18b37c5ac9,
	0x1146a44f13, 0x117299ca84, 0x111e6fe55d, 0x112a5260ca, 0x11db07ee62, 0x11ef3a6bf5, 0x1183cc442c, 0x11b7f1c1bb,
	0x1a4a2e239e, 0x1a7e13a609, 0x1a12e589d0, 0x1a26d80c47, 0x1ad78d82ef, 0x1ae3b00778, 0x1a8f4628a1, 0x1abb7bad36,
	0x134ea3b8ec, 0x137a9e3d7b, 0x13166812a2, 0x1322559735, 0x13d300199d, 0x13e73d9c0a, 0x138bcbb3d3, 0x13bff63644,
	0x1442f705ef, 0x1476ca8078, 0x141a3cafa1, 0x142e012a36, 0x14df54a49e, 0x14eb692109, 0x14879f0ed0, 0x14b3a28b47,
	0x1d467a9e9d, 0x1d72471b0a, 0x1d1eb134d3, 0x1d2a8cb144, 0x1ddbd93fec, 0x1defe4ba7b, 0x1d831295a2, 0x1db72f1035,
	0x164af0f210, 0x167ecd7787, 0x16123b585e, 0x162606ddc9, 0x16d7535361, 0x16e36ed6f6, 0x168f98f92f, 0x16bba57cb8,
	0x1f4e7d6962, 0x1f7a40ecf5, 0x1f16b6c32c, 0x1f228b46bb, 0x1fd3dec813, 0x1fe7e34d84, 0x1f8b15625d, 0x1fbf28e7ca,
	0x084d62c339, 0x08795f46ae, 0x0815a96977, 0x082194ece0, 0x08d0c16248, 0x08e4fce7df, 0x08880ac806, 0x08bc374d91,
	0x0149ef584b, 0x017dd2dddc, 0x011124f205, 0x0125197792, 0x01d44cf93a, 0x01e0717cad, 0x018c875374, 0x01b8bad6e3,
	0x0a456534c6, 0x0a7158b151, 0x0a1dae9e88, 0x0a29931b1f, 0x0ad8c695b7, 0x0aecfb1020, 0x0a800d3ff9, 0x0ab430ba6e,
	0x0341e8afb4, 0x0375d52a23, 0x03192305fa, 0x032d1e806d, 0x03dc4b0ec5, 0x03e8768b52, 0x038480a48b, 0x03b0bd211c,
	0x044dbc12b7, 0x0479819720, 0x041577b8f9, 0x04214a3d6e, 0x04d01fb3c6, 0x04e4223651, 0x0488d41988, 0x04bce99c1f,
	0x0d493189c5, 0x0d7d0c0c52, 0x0d11fa238b, 0x0d25c7a61c, 0x0dd49228b4, 0x0de0afad23, 0x0d8c5982fa, 0x0db864076d,
	0x0645bbe548, 0x06718660df, 0x061d704f06, 0x06294dca91, 0x06d8184439, 0x06ec25c1ae, 0x0680d3ee77, 0x06b4ee6be0,
	0x0f41367e3a, 0x0f750bfbad, 0x0f19fdd474, 0x0f2dc051e3, 0x0fdc95df4b, 0x0fe8a85adc, 0x0f845e7505, 0x0fb063f092,
];
#[rustfmt::skip]
const DUID:[i8;256]=[
	0, 0, 0, -1, 0, -1, -1, 1, 0, -1, -1, 4, -1, 8, 2, -1,
	0, -1, -1, 1, -1, 1, 1, 1, -1, 3, 9, -1, 5, -1, -1, 1,
	0, -1, -1, 10, -1, 6, 2, -1, -1, 3, 2, -1, 2, -1, 2, 2,
	-1, 3, 7, -1, 11, -1, -1, 1, 3, 3, -1, 3, -1, 3, 2, -1,
	0, -1, -1, 4, -1, 6, 12, -1, -1, 4, 4, 4, 5, -1, -1, 4,
	-1, 13, 7, -1, 5, -1, -1, 1, 5, -1, -1, 4, 5, 5, 5, -1,
	-1, 6, 7, -1, 6, 6, -1, 6, 14, -1, -1, 4, -1, 6, 2, -1,
	7, -1, 7, 7, -1, 6, 7, -1, -1, 3, 7, -1, 5, -1, -1, 15,
	0, -1, -1, 10, -1, 8, 12, -1, -1, 8, 9, -1, 8, 8, -1, 8,
	-1, 13, 9, -1, 11, -1, -1, 1, 9, -1, 9, 9, -1, 8, 9, -1,
	-1, 10, 10, 10, 11, -1, -1, 10, 14, -1, -1, 10, -1, 8, 2, -1,
	11, -1, -1, 10, 11, 11, 11, -1, -1, 3, 9, -1, 11, -1, -1, 15,
	-1, 13, 12, -1, 12, -1, 12, 12, 14, -1, -1, 4, -1, 8, 12, -1,
	13, 13, -1, 13, -1, 13, 12, -1, -1, 13, 9, -1, 5, -1, -1, 15,
	14, -1, -1, 10, -1, 6, 12, -1, 14, 14, 14, -1, 14, -1, -1, 15,
	-1, 13, 7, -1, 11, -1, -1, 15, 14, -1, -1, 15, -1, 15, 15, 15,
];

use super::{Grant, ROTATE, fec, patch::Command, vocoder::AmbeStream};
use crate::{Audio, Resampler};
const SYNC: u64 = 0x575d57f7ff;

// Public P25 Phase II downlink whitening, initialized from NET_STS_BCST.
fn whitening(n: u64) -> [u8; 2160] {
    let mut reg = n ^ n >> 4 ^ n >> 9 ^ n >> 15 ^ n >> 20 ^ n >> 34;
    std::array::from_fn(|_| {
        let mut v = 0;
        for _ in 0..2 {
            let bit = reg >> 43 & 1;
            v = v << 1 | bit as u8;
            reg <<= 1;
            if bit != 0 {
                reg ^= 1 << 40 | 1 << 35 | 1 << 29 | 1 << 24 | 1 << 10 | 1;
            }
        }
        v
    })
}

pub struct Tdma {
    mask: [u8; 2160],
    window: [u64; 4],
    rotation: usize,
    pos: usize,
    index: Option<usize>,
    allowance: usize,
    misses: usize,
    frame: [u8; 180],
    slots: [Slot; 2],
    pub(super) patches: Vec<Command>,
    pub(super) signaling: Vec<(u32, bool, [u8; 21])>,
}
#[derive(Default)]
struct Slot {
    grant: Grant,
    src: u32,
    clear: bool,
    idle: bool,
    blocked: bool,
    emergency: bool,
    filter: Resampler,
    decoder: Option<Box<AmbeStream>>,
    fragments: [Option<[u8; 4]>; 5],
    first: Option<usize>,
}
impl Tdma {
    pub fn new(network: u64) -> Self {
        Self {
            mask: whitening(network),
            window: [0; 4],
            rotation: 0,
            pos: 0,
            index: None,
            allowance: 0,
            misses: 0,
            frame: [0; 180],
            slots: Default::default(),
            patches: vec![],
            signaling: vec![],
        }
    }
    pub fn receive(
        &mut self,
        dibits: &[u8],
        grants: [Grant; 2],
        rate: usize,
        out: &mut Vec<Audio>,
    ) {
        for (s, g) in self.slots.iter_mut().zip(grants) {
            let old = s.grant;
            if old.group != g.group || old.encrypted != g.encrypted || old.src != g.src {
                // A source learned late must not unmute a known encrypted call.
                let blocked = s.blocked
                    && g.group == old.group
                    && (g.src == 0 || old.src == 0 || old.src == g.src);
                *s = Slot {
                    grant: g,
                    src: g.src,
                    blocked: blocked || g.encrypted,
                    ..Default::default()
                };
            }
            s.grant.emergency = g.emergency;
        }
        for &x in dibits {
            let mut sync = None;
            for (i, w) in self.window.iter_mut().enumerate() {
                *w = (*w << 2 | ROTATE[i][x as usize] as u64) & 0xffffffffff;
                if (self.allowance == 0 || self.rotation == i) && (*w ^ SYNC).count_ones() <= 4 {
                    sync = Some(i);
                }
            }
            if let Some(i) = sync {
                if self.allowance == 0 || !(17..=21).contains(&self.pos) {
                    self.index = None;
                    self.misses = 0;
                    for s in &mut self.slots {
                        s.reset_voice();
                    }
                }
                self.allowance = 10;
                self.rotation = i;
                self.pos = 20;
                for j in 0..20 {
                    self.frame[j] = ((self.window[i] >> (38 - 2 * j)) & 3) as u8;
                }
                continue;
            }
            if self.allowance == 0 {
                continue;
            }
            self.frame[self.pos] = ROTATE[self.rotation][x as usize];
            self.pos += 1;
            if self.pos == 180 {
                self.pos = 0;
                self.allowance -= 1;
                self.burst(rate, out);
            }
        }
    }
    fn burst(&mut self, rate: usize, out: &mut Vec<Audio>) {
        let word = self.frame[..20]
            .iter()
            .fold(0u64, |v, &x| v << 2 | x as u64);
        self.index = self.index.map(|i| (i + 1) % 12);
        if (word ^ SYNC).count_ones() > 5 {
            let (idx, dist) = ISCH
                .iter()
                .enumerate()
                .map(|(i, &w)| (i, (word ^ w).count_ones()))
                .min_by_key(|v| v.1)
                .unwrap();
            if dist < 8 && idx >> 5 < 2 && (idx >> 3) & 3 < 3 {
                self.misses = 0;
                self.index = Some(4 * ((idx >> 3) & 3) + (idx >> 5));
            } else {
                self.misses += 1;
                if self.misses > 3 {
                    for s in &mut self.slots {
                        s.reset_voice();
                    }
                    self.allowance = 0;
                    return;
                }
            }
        }
        let Some(index) = self.index else { return };
        let slot = (index & 1) ^ usize::from(index >= 10);
        let s = &mut self.slots[slot];
        if s.grant.group == 0 || s.grant.encrypted {
            return;
        }
        let b = &mut self.frame[10..];
        let kind = DUID[(b[10] << 6 | b[47] << 4 | b[132] << 2 | b[169]) as usize];
        if kind < 12 {
            for (v, &m) in b.iter_mut().zip(&self.mask[index * 180..]) {
                *v ^= m;
            }
        }
        let pos = index / 2;
        // Missing the 2V boundary invalidates the previous clear decision.
        if pos < 5 && s.first == Some((pos + 1) % 5) && kind != 6 {
            s.reset_voice();
        }
        match kind {
            9 | 15 | 3 | 12 => {
                let fast = matches!(kind, 9 | 15);
                if let Some(data) = mac_data(b, fast) {
                    // Preserve CRC-checked signaling, including unknown structures.
                    // PTT bodies and their encryption metadata stay out of history.
                    if matches!(data[0] >> 5, 3 | 4 | 6) {
                        self.signaling.push((s.grant.group, fast, data));
                    }
                    s.mac(&data, fast, pos, &mut self.patches);
                }
            }
            0 | 6 if pos < 5 => s.voice(b, kind == 6, pos, rate, out),
            -1 if pos < 5 && s.first.is_some() && !s.idle && !s.blocked && s.clear => {
                if let Some(d) = s.decoder.as_mut() {
                    let mut pcm = [0.; 640];
                    d.conceal(&mut pcm);
                    s.emit(&pcm, rate, out, [0; 4]);
                }
            }
            _ => (),
        }
    }
}
fn hexbit(b: &[u8]) -> u8 {
    b[0] << 4 | b[1] << 2 | b[2]
}
fn source(b: &[u8]) -> u32 {
    u32::from_be_bytes([0, b[0], b[1], b[2]])
}
impl Slot {
    fn reset_voice(&mut self) {
        self.clear = false;
        self.fragments = [None; 5];
        self.first = None;
        self.decoder = None;
        self.filter = Resampler::default();
    }
    fn emit(&mut self, pcm: &[f32], rate: usize, out: &mut Vec<Audio>, tone_ids: [u8; 4]) {
        out.push(Audio {
            system: self.grant.system,
            group: self.grant.group,
            patch_from: None,
            emergency: self.emergency || self.grant.emergency.unwrap_or(false),
            src: self.src,
            freq: self.grant.freq,
            samples: self.filter.convert(pcm, rate),
            tone_ids,
            ..Default::default()
        });
    }
    fn voice(&mut self, b: &[u8], last: bool, pos: usize, rate: usize, out: &mut Vec<Audio>) {
        // Match Go late entry. ESS in this 2V describes the *next* superframe.
        let forward = !self.idle && !self.blocked;
        if !last {
            self.fragments[pos] = Some(std::array::from_fn(|i| hexbit(&b[84 + 3 * i..])));
        } else {
            let first = (pos + 1) % 5;
            self.first = Some(first);
            let mut ess = [0; 44];
            let mut missing = vec![];
            for i in 0..4 {
                if let Some(data) = self.fragments[(first + i) % 5] {
                    ess[4 * i..4 * i + 4].copy_from_slice(&data);
                } else {
                    missing.extend(4 * i..4 * i + 4);
                }
            }
            for i in 0..28 {
                ess[16 + i] = hexbit(&b[84 + 3 * i + usize::from(i >= 16)..]);
            }
            let valid = fec::correct(&mut ess, 28, &missing);
            let clear = valid && (ess[0] << 2 | ess[1] >> 4) == 0x80;
            debug!("TDMA ESS valid={valid} clear={clear}");
            if valid && !clear {
                self.blocked = true;
            }
            self.clear = clear && !self.blocked;
            self.fragments = [None; 5];
        }
        if !forward {
            return;
        }
        let d = self.decoder.get_or_insert_with(Default::default);
        let mut pcm = [0.; 640];
        let len = if last { 320 } else { 640 };
        let mut rejected = 0;
        let mut tones = [0; 4];
        for (i, (chunk, off)) in pcm[..len]
            .as_chunks_mut::<160>()
            .0
            .iter_mut()
            .zip([11, 48, 96, 133])
            .enumerate()
        {
            let ambe = fec::ambe(&b[off..off + 36]);
            if let Some(super::vocoder::Ambe::Tone(id, _)) = &ambe {
                tones[i] = *id as u8;
            }
            rejected += usize::from(ambe.is_none());
            if let Some(frame) = d.decode(ambe) {
                chunk.copy_from_slice(&frame);
            }
        }
        debug!(
            "TDMA speech tg={} src={} samples={len} freq={} ambe_frames={} ambe_rejected={rejected}",
            self.grant.group,
            self.src,
            self.grant.freq,
            len / 160
        );
        self.emit(&pcm[..len], rate, out, tones);
        if self.blocked {
            self.decoder = None;
            self.filter = Resampler::default();
        }
    }
    fn mac(&mut self, data: &[u8; 21], fast: bool, pos: usize, patches: &mut Vec<Command>) {
        let op = data[0] >> 5;
        match op {
            1 => {
                self.reset_voice();
                self.emergency = false;
                let group = u16::from_be_bytes([data[16], data[17]]) as u32;
                self.clear = data[10] == 0x80 && group == self.grant.group;
                self.idle = false;
                self.blocked = !self.clear;
                self.src = source(&data[13..]);
                self.first = (pos < 5).then_some((pos + ((data[0] >> 2) & 7) as usize + 1) % 5);
                debug!("TDMA PTT clear={} tg={group}", self.clear);
            }
            2 | 3 => {
                self.reset_voice();
                self.emergency = false;
                self.idle = true;
                self.src = 0;
            }
            _ => (),
        }
        if matches!(op, 3 | 4 | 6) {
            self.signaling(&data[1..if fast { 18 } else { 21 }], op == 4, patches);
        }
    }
    // Walk complete MAC structures only. Never search arbitrary payload
    // bytes for a vendor opcode, including inside PTT or END_PTT.
    fn signaling(&mut self, mut msg: &[u8], active: bool, patches: &mut Vec<Command>) {
        while !msg.is_empty() {
            let n = match msg[0] {
                0x42 | 0x7c => 9,
                1 => 7,
                0x21 => 14,
                0x80..=0xbf if msg.len() >= 3 => usize::from(msg[2] & 0x3f),
                _ => return,
            };
            if n < 3 || n > msg.len() {
                return;
            }
            let (part, remaining) = msg.split_at(n);
            msg = remaining;
            if let Some(cmd) = Command::mac(part) {
                patches.push(cmd);
            } else if active {
                // Motorola regroup voice user structures carry the
                // supergroup, not the individual working talkgroup.
                let (opts, user) = match part {
                    [1 | 0x21, opts, user @ ..] => (*opts, user),
                    [0x80, 0x90, _, user @ ..] if n == 8 => (0, user),
                    [0xa0, 0x90, _, opts, user @ ..] if n == 16 => (*opts, user),
                    _ => continue,
                };
                let group = u16::from_be_bytes([user[0], user[1]]) as u32;
                if group != self.grant.group || opts & 0x40 != 0 || self.grant.encrypted {
                    self.reset_voice();
                    self.blocked = true;
                    return;
                }
                if opts & 0x80 != 0 && !self.emergency {
                    debug!(
                        "P25 emergency MAC system={} tgid={group}",
                        self.grant.system
                    );
                    self.emergency = true;
                }
                self.idle = false;
                if !self.blocked && self.src == 0 {
                    self.src = source(&user[2..]);
                }
            }
        }
    }
}

// Punctured FACCH/SACCH. A corrected message still has to pass CRC-12.
fn mac_data(b: &[u8], fast: bool) -> Option<[u8; 21]> {
    let (first, last, target) = if fast { (9, 54, 144) } else { (5, 57, 168) };
    let mut block = [0; 63];
    for (n, i) in (11..169)
        .filter(|&i| i != 47 && i != 132 && !(fast && (79..100).contains(&i)))
        .enumerate()
    {
        let j = first + n / 3;
        block[j] = block[j] << 2 | b[i];
    }
    for attempt in 0..2 {
        let mut data = [0; 21];
        let (mut crc, mut check) = (0u16, 0u16);
        for n in 0..target + 12 {
            let x = block[first + n / 6] >> (5 - n % 6) & 1;
            if n < target {
                data[n / 8] = data[n / 8] << 1 | x;
                let feedback = (crc >> 11) ^ x as u16;
                crc = crc << 1 & 4095;
                if feedback != 0 {
                    crc ^= 0x897;
                }
            } else {
                check = check << 1 | x as u16;
            }
        }
        if crc ^ 4095 == check {
            return Some(data);
        }
        if attempt == 1 {
            break;
        }
        let missing: Vec<_> = (0..first).chain(last..63).collect();
        if !fec::correct(&mut block, 28, &missing) {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjacent_slots() {
        let mut t = Tdma::new(0xbee003ab3a7);
        let grants = [100, 101].map(|group| Grant {
            group,
            ..Default::default()
        });
        let mut out = vec![];
        for x in include_bytes!("../../tests/data/tdma.dibits")
            .iter()
            .filter(|v| v.is_ascii_digit())
        {
            t.receive(&[x - b'0'], grants, 24000, &mut out);
        }
        assert_eq!(out.len(), 1);
        let a = &out[0];
        assert_eq!((a.group, a.src, a.samples.len()), (100, 0x10203, 1920));
        assert!(a.samples.iter().any(|x| *x != 0.));
        assert!(t.slots[1].blocked);
    }
    #[test]
    fn loss_of_sync_and_late_source_do_not_unmute() {
        let mut receiver = Tdma::new(1);
        let mut grants = [
            Grant {
                group: 100,
                ..Default::default()
            },
            Grant::default(),
        ];
        receiver.receive(&[], grants, 24000, &mut vec![]);
        let slot = &mut receiver.slots[0];
        slot.signaling(&[1, 64, 0, 100, 1, 2, 3], true, &mut vec![]);
        assert!(slot.blocked);
        slot.reset_voice();
        grants[0].src = 0x10203;
        receiver.receive(&[], grants, 24000, &mut vec![]);
        assert!(receiver.slots[0].blocked);
        grants[0].group = 101;
        receiver.receive(&[], grants, 24000, &mut vec![]);
        assert!(!receiver.slots[0].blocked);
    }
    #[test]
    fn motorola_voice_user_uses_supergroup_and_checks_call_state() {
        let mut slot = Slot::default();
        slot.grant.group = 100;
        slot.signaling(&[0x80, 0x90, 8, 0, 100, 1, 2, 3], true, &mut vec![]);
        assert_eq!(slot.src, 0x10203);
        slot.signaling(&[0x80, 0x90, 8, 0, 101, 1, 2, 3], true, &mut vec![]);
        assert!(slot.blocked);
    }
    #[test]
    fn associated_signaling_respects_structure_boundaries_and_voice_state() {
        let mut slot = Slot::default();
        slot.grant.group = 100;
        let mut cmds = vec![];
        let add = [0x81, 0x90, 7, 0, 100, 0, 101];
        let delete = [0x89, 0x90, 7, 0, 100, 0, 101];
        let user = [1, 0x80, 0, 100, 1, 2, 3];
        slot.signaling(&[user, add].concat(), true, &mut cmds);
        assert_eq!(cmds.pop(), Command::mac(&add));
        assert!(slot.emergency && !slot.blocked);
        assert_eq!(slot.src, 0x10203);
        slot.signaling(&delete, false, &mut cmds);
        assert_eq!(cmds.pop(), Command::mac(&delete));
        slot.signaling(&[&[0x80, 0x90, 10][..], &add].concat(), true, &mut cmds);
        slot.signaling(&[&[0x81, 0x90, 0][..], &add].concat(), true, &mut cmds);
        assert!(cmds.is_empty());
        slot.signaling(&[add, [1, 0xc0, 0, 100, 1, 2, 3]].concat(), true, &mut cmds);
        assert!(slot.blocked);
    }
    #[test]
    fn repaired_mac() {
        for (i, raw) in include_str!("../../tests/data/mac.dibits")
            .lines()
            .enumerate()
        {
            let mut b: Vec<_> = raw.bytes().map(|v| v - 48).collect();
            let expected = mac_data(&b, i == 0).unwrap();
            assert_eq!((expected[10], expected[17]), (0x80, 100));
            b[52] ^= 1;
            b[71] ^= 2;
            assert_eq!(mac_data(&b, i == 0), Some(expected));
            for v in &mut b[11..45] {
                *v ^= 3;
            }
            assert!(mac_data(&b, i == 0).is_none());
        }
    }
}
