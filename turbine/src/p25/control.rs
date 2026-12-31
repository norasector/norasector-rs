use super::{Grant, Modem, fec, frame::Framer};
use crate::config::Band;

pub struct Control {
    pub freq: i64,
    pub(super) modem: Modem,
    frames: Framer,
    pub last_valid: u64,
    pub blocks: Vec<(u16, [u8; 12])>,
}
impl Control {
    pub fn new(b: Band, freq: i64) -> Self {
        Self {
            freq,
            modem: Modem::new(b.rate, freq - b.center, false),
            frames: Framer::default(),
            last_valid: 0,
            blocks: vec![],
        }
    }
    pub fn process(&mut self, iq: &[u8], now: u64) {
        self.frames
            .receive(self.modem.process(iq), |nac, duid, data| {
                if duid != 7 {
                    return true;
                }
                let Some(block) = fec::tsbk(data) else {
                    return false;
                };
                self.last_valid = now;
                self.blocks.push((nac, block));
                debug!(
                    "P25 TSBK decoded frequency={} opcode={} nac={nac}",
                    self.freq,
                    block[0] & 63
                );
                block[0] & 128 != 0
            });
    }
}
#[derive(Clone, Copy)]
struct Identifier {
    base: i64,
    step: i64,
    tdma: bool,
}
#[derive(Default)]
pub struct Plan {
    bands: [Option<Identifier>; 16],
    network: u64,
}

fn opcode(block: [u8; 12]) -> Option<u8> {
    if block[0] & 64 != 0 {
        return None;
    }
    match (block[1], block[0] & 63) {
        (0, v) => Some(v),
        (0x90, 2) => Some(0),
        (0x90, 3) => Some(2),
        _ => None,
    }
}
// Emergency service options are useful even before a band identifier is
// known, or when the channel is outside the current receiver passband.
pub fn emergency_group(block: [u8; 12]) -> Option<u32> {
    if block[2] & 0x80 == 0 {
        return None;
    }
    let start = match opcode(block)? {
        0 => 5,
        3 => 8,
        _ => return None,
    };
    let tg = u16::from_be_bytes([block[start], block[start + 1]]);
    (tg != 0).then_some(tg.into())
}
pub fn metric(block: [u8; 12]) -> Option<&'static str> {
    Some(match opcode(block)? {
        0 => "group_grant",
        2 => "grant_update",
        3 => "explicit_grant_update",
        0x33 => "iden_update_tdma",
        0x34 => "iden_update_vu",
        0x3d => "iden_update",
        0x3b => "net_status",
        0x3a => "rfss_status",
        0x39 => "secondary_control",
        0x38 => "sys_service",
        0x3c => "adj_status",
        0x28 => "grp_affiliation",
        _ => "unknown",
    })
}
impl Plan {
    pub fn update(&mut self, system: u32, nac: u16, block: [u8; 12], grants: &mut Vec<Grant>) {
        let Some(op) = opcode(block) else { return };
        let d = &block[2..10];
        let word = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]);
        let mut publish = |ch: u16, group: u16, src: u32, options: Option<u8>| {
            if ch == 0xffff || group == 0 {
                return;
            }
            let encrypted = options.is_some_and(|v| v & 0x40 != 0);
            let emergency = options.map(|v| v & 0x80 != 0);
            let Some(b) = self.bands[(ch >> 12) as usize] else {
                return;
            };
            if (b.tdma && self.network == 0) || (!b.tdma && encrypted) {
                return;
            }
            let freq = b.base + b.step * i64::from((ch & 4095) >> usize::from(b.tdma));
            let slot = usize::from(b.tdma && (ch & 1) != 0);
            let network = if b.tdma { self.network } else { 0 };
            debug!(
                "group voice channel grant freq={freq} slot={slot} tdma={} encrypted={encrypted} tgid={group} src={src} emergency={} mfid={:#x}",
                b.tdma,
                emergency.unwrap_or(false),
                block[1]
            );
            grants.push(Grant {
                system,
                nac,
                group: group.into(),
                src,
                freq,
                network,
                slot,
                encrypted,
                emergency,
            });
        };
        match op {
            0 => publish(
                word(1),
                word(3),
                u32::from_be_bytes([0, d[5], d[6], d[7]]),
                Some(d[0]),
            ),
            2 => {
                publish(word(0), word(2), 0, None);
                publish(word(4), word(6), 0, None);
            }
            3 => publish(word(2), word(6), 0, Some(d[0])),
            0x33 | 0x34 | 0x3d => {
                let kind = d[0] & 15;
                if op == 0x33 && (kind == 4 || kind > 5) {
                    return;
                }
                let tdma = op == 0x33 && matches!(kind, 3 | 5);
                let base = i64::from(u32::from_be_bytes(d[4..].try_into().unwrap())) * 5;
                let step = i64::from(word(2) & 1023) * 125;
                let id = (d[0] >> 4) as usize;
                self.bands[id] = Some(Identifier { base, step, tdma });
                debug!("identifier update id={id} base={base} spacing={step} tdma={tdma}");
            }
            0x3b => {
                self.network =
                    (u32::from_be_bytes(d[1..5].try_into().unwrap()) as u64) << 12 | nac as u64;
            }
            _ => (),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tdma_grants() {
        let mut p = Plan::default();
        let mut g = vec![];
        for block in [
            [0x3b, 0, 0, 0xbe, 0xe0, 3, 0xab, 0, 0, 0, 0, 0],
            [0x33, 0, 0x23, 0, 0, 100, 10, 37, 21, 132, 0, 0],
            [2, 0, 32, 64, 0, 100, 32, 65, 0, 101, 0, 0],
            [2, 0x90, 64, 32, 64, 0, 100, 1, 2, 3, 0, 0],
            [3, 0, 0, 0, 32, 64, 32, 65, 0, 100, 0, 0],
            [66, 0, 32, 64, 0, 100, 32, 65, 0, 101, 0, 0],
        ] {
            p.update(939, 0x3a7, block, &mut g);
        }
        assert_eq!(g.len(), 4);
        for grant in &g {
            assert_eq!(grant.freq, 851412500);
            assert_eq!(grant.network, 0xbee003ab3a7);
            assert_eq!(grant.group, 100 + grant.slot as u32);
        }
        assert_eq!(g[2].src, 0x10203);
        assert!(g[2].encrypted);
    }
}
