// SPDX-License-Identifier: GPL-3.0-or-later
//! Sparse, frequency-translating decimator for the 12 MS/s receiver.
//! One bank per site. Active carriers share the IQ window and a 200 kHz
//! clock. A grant can join the grid at any USB transfer boundary.
use super::Modem;
use std::f64::consts::TAU;

const RATE: u32 = 12_000_000;
const D: usize = 60;
const STRIDE: usize = 2 * D; // bytes per new window
const PHASES: usize = 32;
const SCALE: f64 = 255. * 127. / D as f64;
type Sample = [f32; 2];

#[repr(C, align(64))]
struct Taps {
    coeff: [[i8; 64]; 15],
    phase: [[f32; 4]; PHASES],
}

#[repr(C)]
struct Lane<'a> {
    taps: &'a Taps,
    next: *mut Sample,
}

unsafe extern "C" {
    fn turbine_bank(
        iq: *const u8,
        lanes: *mut Lane<'_>,
        count: usize,
        windows: usize,
        phase: usize,
    );
    fn turbine_baseband(
        state: *mut u64,
        input: *const Sample,
        outputs: usize,
        out: *mut u8,
    ) -> usize;
}

pub(super) struct Channel {
    taps: Taps,
    samples: Vec<Sample>,
}

impl Channel {
    pub(super) fn new(rate: u32, offset: i64) -> Option<Box<Self>> {
        if rate != RATE || offset % 6250 != 0 {
            return None;
        }
        let omega = TAU * offset as f64 / RATE as f64;
        // The previous integrator carry and current ramp together have
        // weights 0..59, 60..1. Input is I,Q but the modem mixes Q+jI.
        let mut coeff = [[0; 64]; 15];
        for i in 0..2 * D {
            let t = i as i32 - D as i32;
            let (sin, cos) = (omega * t as f64).sin_cos();
            let gain = (D as i32 - t.abs()) as f64 * SCALE;
            let block = &mut coeff[i / 8];
            for (k, x) in [-sin, cos, cos, sin].into_iter().enumerate() {
                let v = (x * gain).round() as i32;
                let hi = (v + 127).div_euclid(255);
                let j = (k / 2) * 16 + (i % 8) * 2 + k % 2;
                block[j] = hi as i8;
                block[j + 32] = (v - hi * 255) as i8;
            }
        }
        // 200 kHz / 6250 Hz = 32. The oscillator never accumulates drift.
        let phase = std::array::from_fn(|i| {
            let (s, c) = (omega * (D * i) as f64).sin_cos();
            [c, s, -s, c].map(|x| (x / SCALE) as f32)
        });
        Some(Box::new(Self {
            taps: Taps { coeff, phase },
            // 13-tap decimator reads eight preceding samples and five new.
            samples: vec![[0.; 2]; 8],
        }))
    }

    pub(super) fn demodulate(&mut self, state: &mut [u64], dibits: &mut Vec<u8>) {
        let bound = (self.samples.len() - 8) / 5;
        dibits.clear();
        dibits.reserve(bound);
        // SAFETY: same initialized state as turbine_demod. Each output
        // reads 13 samples at stride five and writes at most one dibit.
        let n = unsafe {
            turbine_baseband(
                state.as_mut_ptr(),
                self.samples.as_ptr(),
                bound,
                dibits.as_mut_ptr(),
            )
        };
        assert!(n <= bound);
        // SAFETY: the kernel initialized the first n bytes.
        unsafe { dibits.set_len(n) };
        let consumed = bound * 5;
        self.samples.copy_within(consumed.., 0);
        self.samples.truncate(self.samples.len() - consumed);
    }
}

pub struct Bank {
    // Save the preceding 60 pairs plus any incomplete window. Enough
    // extra space to join at most two windows straddling a transfer.
    prefix: [u8; 3 * STRIDE],
    saved: usize,
    phase: usize,
}

impl Default for Bank {
    fn default() -> Self {
        Self {
            prefix: [0; 3 * STRIDE],
            saved: STRIDE,
            phase: 0,
        }
    }
}

impl Bank {
    pub fn prepare<'a>(&mut self, iq: &[u8], modems: impl Iterator<Item = &'a mut Modem>) {
        let iq = &iq[..iq.len() & !1];
        let n = (self.saved + iq.len()) / STRIDE - 1;
        let mut lanes = Vec::new();
        for m in modems {
            if let Some(channel) = &mut m.channel {
                let ch = &mut **channel;
                let start = ch.samples.len();
                ch.samples.resize(start + n, [0.; 2]);
                lanes.push(Lane {
                    taps: &ch.taps,
                    next: ch.samples[start..].as_mut_ptr(),
                });
            }
        }
        // Keep the grid running even when the only active modem is an
        // off-grid control. The next voice grant can still use the bank.
        let head = self.saved.div_ceil(STRIDE);
        let start = head * STRIDE - self.saved;
        let take = iq.len().min(start + STRIDE);
        self.prefix[self.saved..self.saved + take].copy_from_slice(&iq[..take]);
        // SAFETY: the bank advances each disjoint output cursor once per
        // window, across exactly n entries. Each call reads (windows + 1)
        // strides. All buffers and taps stay borrowed until both return.
        unsafe {
            if n != 0 && !lanes.is_empty() {
                turbine_bank(
                    self.prefix.as_ptr(),
                    lanes.as_mut_ptr(),
                    lanes.len(),
                    head.min(n),
                    self.phase,
                );
            }
            if n > head && !lanes.is_empty() {
                turbine_bank(
                    iq[start..].as_ptr(),
                    lanes.as_mut_ptr(),
                    lanes.len(),
                    n - head,
                    (self.phase + head) % PHASES,
                );
            }
        }
        self.phase = (self.phase + n) % PHASES;
        self.saved += iq.len();
        self.saved -= n * STRIDE;
        if n < head {
            self.prefix
                .copy_within(n * STRIDE..n * STRIDE + self.saved, 0);
        } else {
            self.prefix[..self.saved].copy_from_slice(&iq[iq.len() - self.saved..]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{hint::black_box, time::Instant};

    const OFFSETS: [i64; 16] = [
        2_056_250, 2_806_250, -2_281_250, -2_781_250, 2_306_250, -1_843_750, -3_256_250, 381_250,
        -306_250, 918_750, -1_193_750, 1_831_250, 4_218_750, -4_606_250, 3_093_750, -3_493_750,
    ];

    fn channels(count: usize, bank: bool) -> Vec<Modem> {
        OFFSETS[..count]
            .iter()
            .enumerate()
            .map(|(i, &freq)| {
                if bank {
                    Modem::new(RATE, freq, i != 0)
                } else {
                    Modem::paired(RATE, freq, i != 0)
                }
            })
            .collect()
    }

    #[test]
    fn matches_direct_convolution() {
        // Compare independently with a double precision mixer on the raw
        // stream. Include extreme values and both edges of the RF band.
        let mut iq = vec![128; STRIDE];
        iq.extend(super::super::tests::noise(STRIDE * 99));
        let offsets = [0, 2_056_250, -2_281_250, 5_968_750, -5_968_750];
        let mut bins = offsets.map(|f| Modem::new(RATE, f, false));
        Bank::default().prepare(&iq, bins.iter_mut());
        for (bin, freq) in bins.iter().zip(offsets) {
            let samples = &bin.channel.as_ref().unwrap().samples[8..];
            assert_eq!(samples.len(), 100);
            let mut err = 0.;
            for (i, sample) in samples.iter().enumerate() {
                let mut z = [0.; 2];
                for j in 0..2 * D {
                    let Some(k) = (D * i + j).checked_sub(D) else {
                        continue;
                    };
                    let a = iq[2 * k] as i8 as f64;
                    let b = iq[2 * k + 1] as i8 as f64;
                    let (s, c) = (TAU * freq as f64 * k as f64 / RATE as f64).sin_cos();
                    let weight = (D - j.abs_diff(D)) as f64;
                    z[0] += weight * (b * c - a * s);
                    z[1] += weight * (a * c + b * s);
                }
                for j in 0..2 {
                    err += (z[j] - sample[j] as f64).powi(2);
                }
            }
            let rms = (err / 200.).sqrt();
            assert!(rms < 1., "offset={freq} rms={rms}");
        }
    }

    #[test]
    fn aliases_at_channel_center() {
        // An input tone displaced by k * 200 kHz lands at channel center
        // after decimation. No downstream filter can remove that leakage.
        use num_complex::Complex64 as C;
        for freq in [0, 1_500_000, 2_056_250, -2_281_250, 2_456_250] {
            let ch = Channel::new(RATE, freq).unwrap();
            let response = |hz: i64| {
                (0..2 * D)
                    .map(|i| {
                        let block = &ch.taps.coeff[i / 8];
                        let pos = 2 * (i % 8) + 1; // Q coefficient, real and imaginary
                        let coeff = |j: usize| 255. * block[j] as f64 + block[j + 32] as f64;
                        let w = -TAU * hz as f64 * (i as f64 - D as f64) / RATE as f64;
                        C::new(coeff(pos), coeff(pos + 16)) * C::from_polar(1., w)
                    })
                    .sum::<C>()
                    .norm()
            };
            let peak = response(freq);
            for k in 1..D {
                let ratio = response(freq + k as i64 * 200_000) / peak;
                assert!(ratio < 1e-5, "offset={freq} alias={k} ratio={ratio}");
            }
        }
    }

    #[test]
    fn split_and_join() {
        let iq = super::super::tests::noise(1_000_000);
        let mut single = Bank::default();
        let mut bins = channels(3, true);
        single.prepare(&iq, bins.iter_mut());
        let mut bank = Bank::default();
        let mut split = channels(3, true);
        let mut result: [Vec<u8>; 3] = Default::default();
        let mut pos = 0;
        for len in [0, 2, 118, 124, 116, 240, 262144, 590, 18, 714]
            .into_iter()
            .cycle()
        {
            let end = iq.len().min(pos + len);
            let chunk = &iq[pos..end];
            bank.prepare(chunk, split.iter_mut());
            for (bin, dst) in split.iter_mut().zip(&mut result) {
                dst.extend_from_slice(bin.process(chunk));
            }
            pos = end;
            if end == iq.len() {
                break;
            }
        }
        for (bin, got) in bins.iter_mut().zip(result) {
            assert!(got.len() > 150);
            assert_eq!(bin.process(&iq), got);
        }
    }

    #[test]
    fn late_join_and_fallback() {
        let iq = super::super::tests::noise(262144);
        let mut all = channels(2, true);
        let mut late = channels(2, true);
        let mut bank = Bank::default();
        bank.prepare(&iq[..122], std::iter::empty());
        bank.prepare(&iq[122..246], late[..1].iter_mut());
        bank.prepare(&iq[246..], late.iter_mut());
        Bank::default().prepare(&iq, all.iter_mut());
        assert_eq!(
            late[1].channel.as_ref().unwrap().samples[8..],
            all[1].channel.as_ref().unwrap().samples[10..]
        );
        for (rate, offset) in [(RATE, -1_921_250), (1_000_000, 200_000)] {
            let mut a = Modem::new(rate, offset, true);
            let mut b = Modem::paired(rate, offset, true);
            assert!(a.channel.is_none());
            assert_eq!(a.process(&iq), b.process(&iq));
        }
    }

    #[test]
    #[ignore = "single-thread modem throughput, release only"]
    fn bank_bench() {
        let iq = super::super::tests::noise(262144);
        for count in [1, 2, 4, 8, 16] {
            let repeats = 1024 / count;
            for use_bank in [false, true, true, false, false, true] {
                let mut bank = Bank::default();
                let mut bins = channels(count, use_bank);
                let mut step = || {
                    if use_bank {
                        bank.prepare(black_box(&iq), bins.iter_mut());
                    }
                    for m in &mut bins {
                        black_box(m.process(black_box(&iq)));
                    }
                };
                for _ in 0..4 {
                    step();
                }
                let start = Instant::now();
                for _ in 0..repeats {
                    step();
                }
                let msps = repeats as f64 * 131072. / start.elapsed().as_secs_f64() / 1e6;
                println!(
                    "carriers={count} {} {msps:.2} MS/s",
                    if use_bank { "bank" } else { "paired" }
                );
            }
        }
    }
}
