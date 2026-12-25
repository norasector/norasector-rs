//! A rational channel offset can repeat after a few decimation windows.
//! The rounded phase step rarely completes an exact revolution. Reuse the
//! table only while every phase still addresses the same oscillator bin.
use super::{C, Complex64, OSC_BITS, OSC_LEN, product};

const SHIFT: u32 = u32::BITS - OSC_BITS;
const MASK: u32 = (1 << SHIFT) - 1;

pub(super) struct Cycle {
    values: Vec<[Complex64; 2]>,
    cursor: usize,
    remaining: usize,
    slip: i32,
}

impl Cycle {
    pub(super) fn new(step: u32, decim: usize) -> Option<Self> {
        if decim < 4 {
            return None;
        }
        // Look for a period ending on a window boundary. Rounding the
        // ideal step adds at most half a phase unit per sample.
        // 32 windows cover the 6.25 kHz raster at 200 kHz. Cap the
        // table at 64 KiB per modem even at higher input rates.
        let len = (1..=32)
            .map(|k| k * decim)
            .take_while(|&n| n <= 2048)
            .find(|&n| (step.wrapping_mul(n as u32) as i32).unsigned_abs() <= n as u32 / 2)?;
        Some(Self {
            values: vec![[Complex64::default(); 2]; len],
            cursor: 0,
            remaining: 0,
            slip: step.wrapping_mul(len as u32) as i32,
        })
    }

    /// The caller splits USB transfers at decimation boundaries. The
    /// cycle spans whole windows, so each slice stays inside the table.
    #[inline]
    pub(super) fn accumulate(
        &mut self,
        input: &[u8],
        phase: u32,
        step: u32,
        osc: &[Complex64; OSC_LEN],
        sum: C,
        ramp: C,
    ) -> (C, C) {
        let rotations = self.next(phase, step, input.len() / 2, osc);
        // SAFETY: this module is compiled only when NEON is enabled.
        unsafe { mix(input, rotations, sum, ramp) }
    }

    #[inline]
    fn next(
        &mut self,
        phase: u32,
        step: u32,
        n: usize,
        osc: &[Complex64; OSC_LEN],
    ) -> &[[Complex64; 2]] {
        if self.remaining == 0 {
            self.refill(phase, step, osc);
        }
        let start = self.cursor;
        self.cursor += n;
        if self.cursor == self.values.len() {
            self.cursor = 0;
            self.remaining -= 1;
        }
        &self.values[start..start + n]
    }

    #[inline(never)]
    fn refill(&mut self, mut phase: u32, step: u32, osc: &[Complex64; OSC_LEN]) {
        let mut margin = MASK;
        for value in &mut self.values {
            let v = osc[(phase >> SHIFT) as usize];
            // Q + jI times (c + js) = Q * [c,s] + I * [-s,c].
            *value = [v, Complex64::new(-v.im, v.re)];
            // Distance to the last valid phase in the direction of drift.
            let low = phase & MASK;
            margin = margin.min(if self.slip < 0 { low } else { MASK - low });
            phase = phase.wrapping_add(step);
        }
        // Include this pass. With zero slip the coefficients never change.
        self.remaining = match margin.checked_div(self.slip.unsigned_abs()) {
            Some(repeats) => 1 + repeats as usize,
            None => usize::MAX,
        };
    }
}

#[inline]
#[target_feature(enable = "neon")]
fn mix(input: &[u8], rotations: &[[Complex64; 2]], mut sum: C, mut ramp: C) -> (C, C) {
    use core::arch::aarch64::*;
    debug_assert_eq!(input.len(), rotations.len() * 2);
    let (chunks, tail) = input.as_chunks::<8>();
    // Each lane carries one component of the complex integrator. Widen
    // four signed IQ pairs at a time, keeping both sums in sample order.
    let mut acc = vset_lane_f32::<1>(sum.im, vdup_n_f32(sum.re));
    let mut tri = vset_lane_f32::<1>(ramp.im, vdup_n_f32(ramp.re));
    for (bytes, coeffs) in chunks.iter().zip(rotations.as_chunks::<4>().0) {
        let iq = vmovl_s8(vcreate_s8(u64::from_le_bytes(*bytes)));

        let halves = [vmovl_s16(vget_low_s16(iq)), vmovl_high_s16(iq)];
        for (half, pair) in halves.into_iter().zip(coeffs.as_chunks::<2>().0) {
            let f = vcvtq_f32_s32(half);
            let samples = [vcvt_f64_f32(vget_low_f32(f)), vcvt_high_f64_f32(f)];
            for (v, &[w, z]) in samples.into_iter().zip(pair) {
                let rot = vsetq_lane_f64::<1>(w.im, vdupq_n_f64(w.re));
                let imag = vsetq_lane_f64::<1>(z.im, vdupq_n_f64(z.re));
                // Round only after the complex multiply, as in product().
                let y = vfmaq_laneq_f64::<0>(vmulq_laneq_f64::<1>(rot, v), imag, v);
                acc = vadd_f32(acc, vcvt_f32_f64(y));
                tri = vadd_f32(tri, acc);
            }
        }
    }
    sum = C::new(vget_lane_f32::<0>(acc), vget_lane_f32::<1>(acc));
    ramp = C::new(vget_lane_f32::<0>(tri), vget_lane_f32::<1>(tri));
    for (pair, &w) in tail
        .as_chunks::<2>()
        .0
        .iter()
        .zip(&rotations[chunks.len() * 4..])
    {
        sum += product(C::new(pair[1] as i8 as f32, pair[0] as i8 as f32), w[0]);
        ramp += sum;
    }
    (sum, ramp)
}

#[cfg(test)]
mod tests {
    use super::{C, Cycle};
    use crate::p25::modem::{Modem, OSC};

    #[test]
    fn no_cycle_for_short_windows_or_irregular_offsets() {
        assert!(Cycle::new(0, 3).is_none());
        assert!(
            Modem::new(12_000_000, -1_921_250, false)
                .mixer
                .cycle
                .is_none()
        );
    }

    #[test]
    fn partial_transfers_and_oscillator_drift_match_scalar() {
        let mut seed = 47u32;
        let iq: [u8; 200] = std::array::from_fn(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        });
        for (rate, offset) in [
            (12_000_000, -1_012_500),
            (12_000_000, 1_012_500),
            (12_000_000, 2_056_250),
            (12_000_000, 0),
            (1_000_000, 12_500),
            (2_000_000, -6_250),
        ] {
            let mut fast = Modem::new(rate, offset, false).mixer;
            let mut scalar = Modem::new(rate, offset, false).mixer;
            scalar.cycle = None;
            assert!(fast.cycle.is_some());
            let mut phase = u32::MAX - 11;
            for window in 0..6000 {
                let split = window % (fast.decim + 1);
                let input = &iq[..2 * fast.decim];
                let mut sum = C::default();
                let mut ramp = C::default();
                for part in [&input[..2 * split], &input[2 * split..]] {
                    if part.is_empty() {
                        continue;
                    }
                    let expected = scalar.integrate(part, &OSC, sum, ramp, phase);
                    let actual = fast.integrate(part, &OSC, sum, ramp, phase);
                    assert_eq!(
                        actual, expected,
                        "rate={rate} offset={offset} window={window} split={split}"
                    );
                    (sum, ramp, phase) = actual;
                }
            }
        }
    }
}
