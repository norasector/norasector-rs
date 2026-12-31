//! Opt-in CQPSK modem and control-channel FEC for the full receiver on Apple Silicon.
use std::sync::Once;

#[cfg(feature = "channelizer")]
#[path = "channelizer.rs"]
mod channelizer;
#[cfg(feature = "channelizer")]
pub use channelizer::Bank;

static OSC: Once = Once::new();

unsafe extern "C" {
    fn turbine_state_words() -> usize;
    fn turbine_osc();
    fn turbine_bch_init();
    fn turbine_nid(bits: u64) -> i32;
    fn turbine_tsbk(dibits: *const u8, out: *mut u8) -> u32;
    fn turbine_init(state: *mut u64, rate: u32, offset: i32, tdma: u32);
    fn turbine_demod(state: *mut u64, input: *const u8, pairs: usize, output: *mut u8) -> usize;
}

pub fn nid(dibits: &[u8]) -> Option<(u16, u8)> {
    static BCH: Once = Once::new();
    let raw = dibits.iter().fold(0u64, |a, &d| a << 2 | d as u64);
    // SAFETY: populate the lookup tables before any concurrent reads.
    BCH.call_once(|| unsafe { turbine_bch_init() });
    // SAFETY: all 64-bit inputs are valid.
    let result = unsafe { turbine_nid(raw) };
    (result >= 0).then_some(((result >> 4) as u16, (result & 15) as u8))
}

pub fn tsbk(dibits: &[u8]) -> Option<[u8; 12]> {
    let input: &[u8; 98] = dibits.try_into().ok()?;
    let mut out = [0; 12];
    // SAFETY: the decoder reads 98 bytes and writes at most 12.
    let ok = unsafe { turbine_tsbk(input.as_ptr(), out.as_mut_ptr()) };
    (ok != 0).then_some(out)
}

pub struct Modem {
    #[cfg(feature = "channelizer")]
    channel: Option<Box<channelizer::Channel>>,
    state: Box<[u64]>,
    dibits: Vec<u8>,
}

impl Modem {
    pub fn new(rate: u32, offset: i64, tdma: bool) -> Self {
        Self {
            #[cfg(feature = "channelizer")]
            channel: channelizer::Channel::new(rate, offset),
            ..Self::paired(rate, offset, tdma)
        }
    }

    fn paired(rate: u32, offset: i64, tdma: bool) -> Self {
        assert!((200_000..=20_000_000).contains(&rate));
        // SAFETY: returns the constant state size in u64 units.
        let words = unsafe { turbine_state_words() };
        let mut state = vec![0; words].into_boxed_slice();
        // SAFETY: one writer initializes the oscillator before any consumer.
        OSC.call_once(|| unsafe { turbine_osc() });
        // SAFETY: the modem owns the requested number of words. Offsets are in-band.
        unsafe {
            turbine_init(
                state.as_mut_ptr(),
                rate,
                offset.try_into().unwrap(),
                tdma.into(),
            )
        };
        Self {
            #[cfg(feature = "channelizer")]
            channel: None,
            state,
            dibits: Vec::new(),
        }
    }

    pub fn process(&mut self, iq: &[u8]) -> &[u8] {
        #[cfg(feature = "channelizer")]
        if let Some(channel) = &mut self.channel {
            channel.demodulate(&mut self.state, &mut self.dibits);
            return &self.dibits;
        }
        let pairs = iq.len() / 2;
        // Each FIR sample consumes at least five pairs and produces at
        // most one dibit. Account for a partially filled window at entry.
        let bound = pairs / 5 + 1;
        self.dibits.clear();
        self.dibits.reserve(bound);
        // SAFETY: exclusive state, initialized IQ pairs and capacity as above.
        let n = unsafe {
            turbine_demod(
                self.state.as_mut_ptr(),
                iq.as_ptr(),
                pairs,
                self.dibits.as_mut_ptr(),
            )
        };
        assert!(n <= bound);
        // SAFETY: the kernel wrote n consecutive bytes.
        unsafe { self.dibits.set_len(n) };
        &self.dibits
    }
}

#[cfg(test)]
mod tests {
    use super::Modem;
    use crate::p25::modem::Modem as Reference;
    use std::{hint::black_box, time::Instant};

    pub(super) fn noise(size: usize) -> Vec<u8> {
        let mut seed = 19u32;
        (0..size)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn matches_rust() {
        let iq = noise(2_000_000);
        for (rate, offset) in [
            (12_000_000, 2_056_250),
            (12_000_000, -2_781_250),
            (12_000_000, -1_921_250),
            // One, two and many cached windows, plus both signs of drift.
            (12_000_000, 0),
            (12_000_000, 100_000),
            (12_000_000, 2_806_250),
            (12_000_000, -2_281_250),
            (800_000, 6_250),
            (200_000, 0),
            (1_000_000, 200_000),
            (2_000_000, -6_250),
            (20_000_000, 0),
            (1_600_123, -34_789),
        ] {
            for tdma in [false, true] {
                let mut asm = Modem::paired(rate, offset, tdma);
                let mut reference = Reference::new(rate, offset, tdma);
                let expected = reference.process(&iq);
                let mut got = vec![];
                for (i, chunk) in iq.chunks(262144).enumerate() {
                    for part in chunk.chunks([2, 18, 122, 316, 262144][i.min(4)]) {
                        got.extend_from_slice(asm.process(part));
                    }
                }
                let diff = got.iter().zip(expected).position(|(x, y)| x != y);
                assert!(
                    diff.is_none() && got.len() == expected.len(),
                    "{rate} {offset} tdma={tdma} first mismatch {diff:?}, lengths {} vs {}",
                    got.len(),
                    expected.len()
                );
            }
        }
    }

    #[test]
    #[ignore = "single-threaded throughput, run in release with --nocapture"]
    fn throughput() {
        let iq = noise(262144);
        for (rate, offset) in [
            (12_000_000, 2_056_250),
            (12_000_000, -2_781_250),
            (12_000_000, -1_921_250),
            (1_000_000, 200_000),
        ] {
            let mut a = Modem::paired(rate, offset, false);
            let mut r = Reference::new(rate, offset, false);
            assert_eq!(a.process(&iq), r.process(&iq));
            for i in 0..6 {
                let asm = matches!(i, 0 | 3 | 4);
                let start = Instant::now();
                for _ in 0..768 {
                    if asm {
                        black_box(a.process(black_box(&iq)));
                    } else {
                        black_box(r.process(black_box(&iq)));
                    }
                }
                println!(
                    "rate={rate} offset={offset} {} {:.2} MS/s",
                    if asm { "asm" } else { "rust" },
                    768. * 131072. / start.elapsed().as_secs_f64() / 1e6
                );
            }
        }
    }
}
