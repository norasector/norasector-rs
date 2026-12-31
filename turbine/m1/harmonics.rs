// SPDX-License-Identifier: GPL-3.0-or-later
//! Voiced IMBE/AMBE synthesis for the full Apple Silicon receiver.
//! See src/p25/vocoder/mod.rs for the OP25 / mbelib reference and notices.
use super::{PI, Spectrum, WS};
use std::sync::LazyLock;

unsafe extern "C" {
    fn turbine_harmonics(
        twice_cos: *const f64,
        amps: *const f64,
        count: usize,
        dst: *mut f64,
        blocks: usize,
    );
}

// The synthesis matrices depend only on block length. Keep the original
// summation order and coefficient rounding, even on small AMBE blocks.
static WEIGHTS: LazyLock<[Vec<f64>; 25]> = LazyLock::new(|| {
    std::array::from_fn(|n| {
        (0..n * n)
            .map(|i| {
                let (k, j) = (i % n, i / n);
                (PI * k as f64 * (j as f64 + 0.5) / n as f64).cos()
            })
            .collect()
    })
});

pub(super) fn idct(x: &[f64], j: usize) -> f64 {
    let n = x.len();
    let row = &WEIGHTS[n][j * n..(j + 1) * n];
    let mut y = x[0];
    for (value, weight) in x[1..].iter().zip(&row[1..]) {
        y += 2. * value * weight;
    }
    y
}

struct Series {
    // Coefficients begin at harmonic 1. Retain a zero for odd degrees.
    coeff: [f64; 58],
    degree: usize,
}
impl Default for Series {
    fn default() -> Self {
        Self {
            coeff: [0.; 58],
            degree: 0,
        }
    }
}
impl Series {
    fn set(&mut self, h: usize, a: f64) {
        self.coeff[h - 1] = a;
        self.degree = h;
    }

    fn evaluate<const N: usize>(&self, x: &[f64; N]) -> [f64; N] {
        let mut dst = [0.; N];
        if self.degree != 0 {
            let n = self.degree.next_multiple_of(2);
            assert!(N > 0 && N.is_multiple_of(16) && n <= self.coeff.len());
            // SAFETY: all three slices are disjoint. The kernel reads n
            // coefficients and exactly N cosines and writes N f64 samples.
            unsafe {
                turbine_harmonics(x.as_ptr(), self.coeff.as_ptr(), n, dst.as_mut_ptr(), N / 16)
            };
        }
        dst
    }

    // Both overlap windows fit in seven NEON blocks. Seed eight cosine
    // recurrences directly so rounding can accumulate for only 12 steps.
    fn window(&self, phase: f64, omega: f64) -> [f64; 112] {
        let mut x = [0.; 112];
        let step = 2. * (8. * omega).cos();
        for (i, v) in x[..16].iter_mut().enumerate() {
            *v = 2. * (phase + omega * i as f64).cos();
        }
        for i in 16..112 {
            x[i] = step.mul_add(x[i - 8], -x[i - 16]);
        }
        self.evaluate(&x)
    }
}

// For phase p(t) = phase + t * (omega + delta*t/320), the second
// difference at stride eight is constant. Rotate the oscillator and
// its step in eight independent lanes, restarting every 20 ms.
fn swept_cosines(phase: f64, omega: f64, delta: f64) -> [f64; 160] {
    use num_complex::Complex64 as C;
    let mut x = [0.; 160];
    let mut value: [C; 8] = std::array::from_fn(|j| {
        let t = j as f64;
        C::from_polar(2., phase + t * (omega + delta * t / 320.))
    });
    let mut step: [C; 8] = std::array::from_fn(|j| {
        C::from_polar(1., 8. * omega + (16. * j as f64 + 64.) * delta / 320.)
    });
    let change = C::from_polar(1., 128. * delta / 320.);
    for block in x.as_chunks_mut::<8>().0 {
        for j in 0..8 {
            block[j] = value[j].re;
            value[j] *= step[j];
            step[j] *= change;
        }
    }
    x
}

pub(super) fn add(old: &Spectrum, s: &Spectrum, out: &mut [f64; 160]) {
    // Harmonics that share a phase trajectory can be summed as a cosine
    // series. The low, smoothly voiced bands form a separate pair of
    // series because their amplitudes and frequency change within a frame.
    let (mut left, mut right, mut a, mut b) = (
        Series::default(),
        Series::default(),
        Series::default(),
        Series::default(),
    );
    let delta = s.omega - old.omega;
    for h in 1..=old.n.max(s.n) {
        if h < 8 && old.voiced[h] && s.voiced[h] && delta.abs() < 0.1 * s.omega {
            a.set(h, old.amp[h]);
            b.set(h, s.amp[h]);
        } else {
            if old.voiced[h] {
                left.set(h, old.amp[h]);
            }
            if s.voiced[h] {
                right.set(h, s.amp[h]);
            }
        }
    }
    if left.degree > 0 {
        let y = left.window(old.phase, old.omega);
        for i in 0..106 {
            out[i] += 4. * WS[i + 105] * y[i];
        }
    }
    if right.degree > 0 {
        let y = right.window(s.phase - 104. * s.omega, s.omega);
        for i in 56..160 {
            out[i] += 4. * WS[i - 55] * y[i - 56];
        }
    }
    if a.degree > 0 {
        let x = swept_cosines(old.phase, old.omega, delta);
        let (start, end) = (a.evaluate(&x), b.evaluate(&x));
        for i in 0..160 {
            out[i] += 4. * (start[i] + (end[i] - start[i]) * i as f64 / 160.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Synth, reference_idct};
    use super::*;

    #[test]
    fn idct_matches_all_block_sizes() {
        for n in 1..=24 {
            let x: Vec<_> = (0..n).map(|i| (i as f64 * 123.45).sin()).collect();
            for j in 0..n {
                assert_eq!(idct(&x, j), reference_idct(&x, j));
            }
        }
    }

    #[test]
    fn harmonics_match_scalar() {
        // Cover silence, frames with changing pitch/voicing, window ends,
        // the interpolation threshold and a densely voiced spectrum.
        let mut old = Spectrum::new(0, 0.);
        let mut peak = 0f64;
        let mut total = 0.;
        let mut error = 0.;
        let mut frames = 0;
        for n in (9..=56).chain((9..=56).rev()) {
            for mode in 0..8 {
                let mut s = Spectrum::new(n, 0.9254 * PI / (n as f64 + 0.5));
                if (1..=3).contains(&mode) {
                    s.omega = old.omega * [1.0, 1., 1.11110, 1.11112][mode];
                }
                s.phase = if mode == 1 {
                    0.
                } else {
                    (n as f64 * 4.231 + mode as f64).sin() * PI
                };
                for h in 1..=n {
                    s.voiced[h] = match mode {
                        0..=3 => true,
                        4 => false,
                        5 => h == 1,
                        6 => h == n,
                        _ => h % 3 != 0,
                    };
                    s.amp[h] = (1. + (h as f64 * 7.9).sin()) * 500.;
                }
                let mut x = [0.; 160];
                let mut y = [0.; 160];
                Synth::reference_voiced(&old, &s, &mut x);
                add(&old, &s, &mut y);
                for (a, b) in x.into_iter().zip(y) {
                    assert!(b.is_finite());
                    peak = peak.max((a - b).abs());
                    total += a * a;
                    error += (a - b) * (a - b);
                }
                old = s;
                frames += 1;
            }
        }
        let rms = (error / total).sqrt();
        println!("{frames} spectra, relative RMS {rms:.3e}, peak {peak:.3e} PCM units");
        assert!(rms < 1e-9 && peak < 0.001);
    }
}
