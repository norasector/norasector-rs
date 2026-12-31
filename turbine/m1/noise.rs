// SPDX-License-Identifier: GPL-3.0-or-later
//! Real 256-point transform via 128 complex pairs. See the scalar OP25
//! implementation in src/p25/vocoder/mod.rs for the noise and window rules.
use super::{Complex64 as C, FftPlanner, LazyLock, Spectrum, Synth, TAU, Transform, WS};

static FFT: LazyLock<(Transform, Transform)> = LazyLock::new(|| {
    let mut plan = FftPlanner::new();
    (plan.plan_fft_forward(128), plan.plan_fft_inverse(128))
});
static TWIDDLE: LazyLock<[C; 65]> =
    LazyLock::new(|| std::array::from_fn(|k| C::from_polar(1., -TAU * k as f64 / 256.)));

pub(super) fn synthesize(u: &[f64; 211], s: &Spectrum) -> [f64; 256] {
    if s.voiced[1..=s.n].iter().all(|&v| v) {
        // The caller still advances the noise generator and overlap tail.
        return [0.; 256];
    }
    let mut packed = [C::default(); 128];
    for (i, &value) in u.iter().enumerate() {
        let j = (i + 151) & 255;
        let sample = value * WS[i];
        if j & 1 == 0 {
            packed[j / 2].re = sample;
        } else {
            packed[j / 2].im = sample;
        }
    }
    let mut scratch = [C::default(); 128];
    FFT.0.process_with_scratch(&mut packed, &mut scratch);
    let mut x = [C::default(); 129];
    // DC and Nyquist fall outside the speech bands. Split even and odd
    // subsequences for pairs k and 128-k and recover positive frequencies.
    let w = &*TWIDDLE;
    for k in 1..=64 {
        let a = packed[k];
        let b = packed[128 - k].conj();
        let even = (a + b) * 0.5;
        let odd = C::new(a.im - b.im, b.re - a.re) * 0.5 * w[k];
        x[k] = even + odd;
        x[128 - k] = (even - odd).conj();
    }
    Synth::shape_noise(&mut x, s);
    // Invert the split. Omitting both factors of 1/2 here restores the
    // unnormalized gain of the original 256-point inverse transform.
    packed[0] = C::default();
    for k in 1..=64 {
        let a = x[k];
        let b = x[128 - k].conj();
        let even = a + b;
        let odd = (a - b) * w[k].conj();
        let imag = C::new(-odd.im, odd.re);
        packed[k] = even + imag;
        packed[128 - k] = (even - imag).conj();
    }
    FFT.1.process_with_scratch(&mut packed, &mut scratch);
    packed
        .map(|v| [v.re, v.im])
        .as_flattened()
        .try_into()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::super::PI;
    use super::*;
    #[test]
    fn real_fft_matches_complex() {
        let mut d = Synth::default();
        let mut peak = 0f64;
        let mut total = 0.;
        let mut err = 0.;
        for n in 9..=56 {
            for mode in 0..4 {
                let mut s = Spectrum::new(n, 0.9254 * PI / (n as f64 + 0.5));
                for h in 1..=n {
                    s.amp[h] = 100. + h as f64 * 30.;
                    s.voiced[h] = match mode {
                        0 => false,
                        1 => true,
                        2 => h % 2 == 0,
                        _ => h != n,
                    };
                }
                d.noise.copy_within(160.., 0);
                d.fill(51);
                let y = d.reference_noise(&s);
                let z = synthesize(&d.noise, &s);
                for (a, b) in y.into_iter().zip(z) {
                    peak = peak.max((a - b).abs());
                    total += a * a;
                    err += (a - b) * (a - b);
                }
            }
        }
        let rms = (err / total).sqrt();
        println!("192 noise frames, relative RMS {rms:.3e}, peak {peak:.3e} PCM units");
        assert!(rms < 1e-10 && peak < 0.001);
    }
}
