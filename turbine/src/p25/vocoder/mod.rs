//! OP25 software_imbe_decoder.cc (Steve Glass, 2008–2009, GPL-3.0-or-later)
//! and mbelib AMBE-2250 via Turbine. See tables.rs for notices.
#[cfg(feature = "m1-vocoder")]
#[path = "../../../m1/harmonics.rs"]
mod harmonics;
#[cfg(feature = "m1-vocoder")]
#[path = "../../../m1/noise.rs"]
mod noise;
mod tables;
#[cfg(feature = "m1-vocoder")]
use harmonics::idct;
use num_complex::Complex64;
#[cfg(not(feature = "m1-vocoder"))]
use reference_idct as idct;
use rustfft::{Fft, FftPlanner};
use std::{
    f64::consts::{PI, SQRT_2, TAU},
    sync::{Arc, LazyLock},
};
use tables::*;

type Transform = Arc<dyn Fft<f64>>;
#[cfg(any(test, not(feature = "m1-vocoder")))]
static FFT: LazyLock<(Transform, Transform)> = LazyLock::new(|| {
    let mut plan = FftPlanner::new();
    (plan.plan_fft_forward(256), plan.plan_fft_inverse(256))
});

#[derive(Clone)]
struct Spectrum {
    n: usize,
    omega: f64,
    phase: f64,
    log: [f64; 58],
    amp: [f64; 58],
    voiced: [bool; 58],
}
#[cfg(any(test, not(feature = "m1-vocoder")))]
fn reference_idct(x: &[f64], j: usize) -> f64 {
    let mut y = x[0];
    for (k, &v) in x.iter().enumerate().skip(1) {
        y += 2.0 * v * (PI * k as f64 * (j as f64 + 0.5) / x.len() as f64).cos();
    }
    y
}
impl Spectrum {
    fn new(n: usize, omega: f64) -> Self {
        Self {
            n,
            omega,
            phase: 0.,
            log: [0.; 58],
            amp: [0.; 58],
            voiced: [false; 58],
        }
    }
    fn interp(&self, i: usize, n: usize) -> f64 {
        let x = (self.n * i) as f64 / n as f64;
        let j = x as usize;
        let f = x - j as f64;
        (1. - f) * self.log[j] + f * self.log[j + 1]
    }
    fn enhance(&mut self) {
        let (mut a, mut b, mut sum, mut total) = (0., 0., 0., 0.);
        let mut cos = [0.; 58];
        for (i, c) in cos.iter_mut().enumerate().take(self.n + 1).skip(1) {
            *c = (self.omega * i as f64).cos();
            let e = self.amp[i] * self.amp[i];
            a += e;
            b += e * *c;
        }
        let k = 0.96 * PI / (self.omega * a * (a * a - b * b));
        for (i, &c) in cos.iter().enumerate().take(self.n + 1).skip(1) {
            if 8 * i > self.n {
                let w = (self.amp[i] * (k * (a * a + b * b - 2. * a * b * c)).sqrt()).sqrt();
                self.amp[i] *= w.clamp(0.5, 1.2);
            }
            sum += self.amp[i] * self.amp[i];
            total += self.amp[i];
        }
        let scale = (a / sum).sqrt().min(20480. / total);
        for amp in &mut self.amp[1..=self.n] {
            *amp *= scale;
        }
    }
}

pub struct Synth {
    prev: Spectrum,
    noise: [f64; 211],
    tail: [f64; 105],
    gamma: f64,
}
impl Default for Synth {
    fn default() -> Self {
        let mut d = Self {
            prev: Spectrum::new(0, 0.),
            noise: [0.; 211],
            tail: [0.; 105],
            gamma: 0.,
        };
        d.noise[0] = 3147.;
        d.fill(1);
        d
    }
}
impl Synth {
    fn fill(&mut self, start: usize) {
        for i in start..211 {
            self.noise[i] = ((self.noise[i - 1] as u32 * 171 + 11213) % 53125) as f64;
        }
    }
    pub fn imbe(&mut self, bits: &[u8; 88]) -> [f32; 160] {
        let pitch = bits[..6]
            .iter()
            .chain(&bits[86..])
            .fold(0, |v, &b| v * 2 + b as usize);
        if pitch > 207 {
            return [0.; 160];
        }
        let omega = 4. * PI / (pitch as f64 + 39.5);
        let n = (0.9254 * (PI / omega + 0.25).floor()) as usize;
        let mut s = Spectrum::new(n, omega);
        let mut b = [0usize; 58];
        b[2] = (bits[6] * 32 + bits[7] * 16 + bits[8] * 8 + bits[85]) as usize;
        for (j, &bit) in bits[9..84].iter().enumerate() {
            let p = (n - 9) * 75 + j;
            if bit != 0 {
                b[BIT_COLUMN[p]] += BIT_WEIGHT[p];
            }
        }
        for (l, voiced) in s.voiced.iter_mut().enumerate().take(n + 1).skip(1) {
            let shift = n.div_ceil(3).min(12) - l.div_ceil(3).min(12);
            *voiced = b[1] & (1 << shift) != 0;
        }
        let base = (n - 1) * (n - 2) / 2 - 28;
        let mut c = [0.; 57];
        c[0] = ANNEX_E[b[2]];
        for i in 1..n {
            let p = base + i - 1;
            c[i] = STEP_SIZE[p] * (b[i + 2] as f64 - 2f64.powi(BIT_COUNT[p] as i32 - 1) + 0.5);
        }
        let gains: [f64; 6] = c[..6].try_into().unwrap();
        let (mut pos, mut l) = (5, 1);
        for group in 0..6 {
            let size = (n + group) / 6;
            let block = &mut c[pos..pos + size];
            block[0] = idct(&gains, group);
            for j in 0..size {
                s.log[l] = idct(block, j);
                l += 1;
            }
            pos += size - 1;
        }
        let tp = (0.03 * n as f64 - 0.05).clamp(0.4, 0.7);
        let mut mean = 0.;
        for (i, amp) in s.amp.iter_mut().enumerate().take(n + 1).skip(1) {
            *amp = tp * self.prev.interp(i, n);
            mean += *amp;
        }
        for i in 1..=n {
            s.log[i] += s.amp[i] - mean / n as f64;
            s.amp[i] = s.log[i].exp2();
        }
        s.enhance();
        self.render(s)
    }

    fn ambe(&mut self, b: [usize; 9]) -> [f32; 160] {
        let silence = matches!(b[0], 124 | 125);
        let (f, n) = if silence {
            (1. / 32., 14)
        } else {
            (AMBE_W0TABLE[b[0]], AMBE_LTABLE[b[0]])
        };
        let mut s = Spectrum::new(n, TAU * f);
        self.gamma = AMBE_DG[b[2]] + 0.5 * self.gamma;
        let mut gains = [0.; 8];
        gains[1..4].copy_from_slice(&AMBE_PRBA24[b[3]]);
        gains[4..].copy_from_slice(&AMBE_PRBA58[b[4]]);
        let hoc = [
            AMBE_HOCB5[b[5]],
            AMBE_HOCB6[b[6]],
            AMBE_HOCB7[b[7]],
            AMBE_HOCB8[b[8]],
        ];
        self.prev.log[0] = self.prev.log[1];
        let (mut l, mut sum) = (1, 0.);
        for (i, size) in AMBE_LMPRBL[n].into_iter().enumerate() {
            let (a, b) = (idct(&gains, 2 * i), idct(&gains, 2 * i + 1));
            let mut c = [0.; 24];
            c[0] = (a + b) / 2.;
            c[1] = (a - b) / (2. * SQRT_2);
            c[2..6].copy_from_slice(&hoc[i]);
            for j in 0..size {
                s.log[l] = idct(&c[..size], j) + 0.65 * self.prev.interp(l, n);
                sum += s.log[l];
                l += 1;
            }
        }
        let gain = self.gamma - 0.5 * (n as f64).log2() - sum / n as f64;
        for l in 1..=n {
            s.voiced[l] = !silence && AMBE_VUV[b[1]][(l as f64 * 16. * f) as usize] != 0;
            s.log[l] += gain;
            // This rounded factor is part of the OP25 reference.
            #[allow(clippy::approx_constant)]
            let amplitude = (0.693 * s.log[l]).exp();
            s.amp[l] = if s.voiced[l] {
                amplitude
            } else {
                amplitude * 0.2046 / s.omega.sqrt()
            };
        }
        s.enhance();
        self.render(s)
    }

    fn unvoiced(&mut self, s: &Spectrum, out: &mut [f64; 160]) {
        self.noise.copy_within(160.., 0);
        self.fill(51);
        #[cfg(feature = "m1-vocoder")]
        let y = noise::synthesize(&self.noise, s);
        #[cfg(not(feature = "m1-vocoder"))]
        let y = self.reference_noise(s);
        out[..56].copy_from_slice(&self.tail[..56]);
        for i in 56..105 {
            out[i] = (WS[i + 105] * self.tail[i] + WS[i - 55] * y[i + 96]) * WOAA[i];
        }
        out[105..].copy_from_slice(&y[201..]);
        self.tail.copy_from_slice(&y[..105]);
    }

    #[cfg(any(test, not(feature = "m1-vocoder")))]
    fn reference_noise(&self, s: &Spectrum) -> [f64; 256] {
        let mut x = [Complex64::default(); 256];
        for (i, &u) in self.noise.iter().enumerate() {
            x[(i + 151) & 255].re = u * WS[i];
        }
        let mut scratch = [Complex64::default(); 256];
        FFT.0.process_with_scratch(&mut x, &mut scratch);
        Self::shape_noise(&mut x, s);
        for i in 1..128 {
            x[256 - i] = x[i].conj();
        }
        FFT.1.process_with_scratch(&mut x, &mut scratch);
        x.map(|v| v.re)
    }
    fn shape_noise(x: &mut [Complex64], s: &Spectrum) {
        // OP25 rounds to single precision before deciding bin boundaries.
        let edge = |i: usize| ((128. / PI * (i as f64 + 0.5) * s.omega) as f32).ceil() as usize;
        let mut lo = edge(0);
        x[..lo].fill(Complex64::default());
        for l in 1..=s.n {
            let hi = edge(l);
            let band = &mut x[lo..hi];
            let mut scale = 0.;
            if !s.voiced[l] {
                let power: f64 = band.iter().map(|z| z.norm_sqr()).sum();
                if power > 0. {
                    scale = 0.91652 * s.amp[l] * ((hi - lo) as f64 / power).sqrt();
                }
            }
            for z in band {
                *z = z.conj() * scale;
            }
            lo = hi;
        }
        x[lo..129].fill(Complex64::default());
    }
    fn render(&mut self, mut s: Spectrum) -> [f32; 160] {
        let mut out = [0.; 160];
        self.unvoiced(&s, &mut out);
        let old = &self.prev;
        let phase = old.phase + 80. * (old.omega + s.omega);
        s.phase = phase - (phase / TAU).round_ties_even() * TAU;
        Self::voiced(old, &s, &mut out);
        self.prev = s;
        out.map(|v| (v.clamp(-32767., 32767.) / 32768.) as f32)
    }
    #[cfg(feature = "m1-vocoder")]
    fn voiced(old: &Spectrum, s: &Spectrum, out: &mut [f64; 160]) {
        harmonics::add(old, s, out);
    }
    #[cfg(not(feature = "m1-vocoder"))]
    fn voiced(old: &Spectrum, s: &Spectrum, out: &mut [f64; 160]) {
        Self::reference_voiced(old, s, out);
    }
    #[cfg(any(test, not(feature = "m1-vocoder")))]
    fn reference_voiced(old: &Spectrum, s: &Spectrum, out: &mut [f64; 160]) {
        for l in 1..=s.n.max(old.n) {
            let h = l as f64;
            if s.voiced[l] && old.voiced[l] && l < 8 && (s.omega - old.omega).abs() < 0.1 * s.omega
            {
                for (i, v) in out.iter_mut().enumerate() {
                    let t = i as f64;
                    let amp = old.amp[l] + (s.amp[l] - old.amp[l]) * t / 160.;
                    *v += 4.
                        * amp
                        * (h * (old.phase + t * (old.omega + (s.omega - old.omega) * t / 320.)))
                            .cos();
                }
                continue;
            }
            if old.voiced[l] {
                for i in 0..=105 {
                    out[i] += 4.
                        * WS[i + 105]
                        * old.amp[l]
                        * (h * (old.phase + old.omega * i as f64)).cos();
                }
            }
            if s.voiced[l] {
                for i in 56..160 {
                    out[i] += 4.
                        * WS[i - 55]
                        * s.amp[l]
                        * (h * (s.phase + s.omega * (i as f64 - 160.))).cos();
                }
            }
        }
    }
}

#[derive(Default)]
pub struct AmbeStream {
    synth: Synth,
    speech: bool,
    repeats: usize,
    tone: usize,
    level: usize,
    position: u64,
}
pub enum Ambe {
    Speech([usize; 9]),
    Tone(usize, usize),
}
impl AmbeStream {
    pub fn decode(&mut self, frame: Option<Ambe>) -> Option<[f32; 160]> {
        match frame {
            Some(Ambe::Speech(b)) => {
                self.speech = true;
                self.tone = 0;
                self.repeats = 0;
                return Some(self.synth.ambe(b));
            }
            Some(Ambe::Tone(id, level)) => {
                self.speech = false;
                self.repeats = 0;
                if id != self.tone {
                    self.position = 0;
                }
                self.tone = id;
                self.level = level;
            }
            None => {
                if self.repeats >= 3 {
                    return None;
                }
                self.repeats += 1;
                if self.speech {
                    // Repeat the enhanced spectrum, keeping prediction history intact.
                    let mut s = self.synth.prev.clone();
                    if self.repeats > 1 {
                        for a in &mut s.amp {
                            *a *= if self.repeats == 2 { 0.5 } else { 0. };
                        }
                    }
                    return Some(self.synth.render(s));
                }
            }
        }
        let [f, g] = match self.tone {
            5..=122 => [31.25 * self.tone as f64; 2],
            128..=163 => TONE_PAIRS[self.tone - 128],
            _ => return None,
        };
        let gain = self.level as f64 * 75. / 65536.;
        Some(std::array::from_fn(|_| {
            let phase = self.position as f64 * TAU / 8000.;
            self.position += 1;
            (gain * ((phase * f).sin() + (phase * g).sin())) as f32
        }))
    }
    pub fn conceal(&mut self, dst: &mut [f32]) {
        dst.fill(0.);
        if !self.speech {
            self.repeats = 3;
            return;
        }
        for chunk in dst.as_chunks_mut::<160>().0 {
            if let Some(pcm) = self.decode(None) {
                chunk.copy_from_slice(&pcm)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    include!("refs.rs");
    fn compare(reference: &[i32], mut decode: impl FnMut(usize) -> [f32; 160], tol: f64) {
        let (mut power, mut err) = (0., 0.);
        for (i, frame) in reference.as_chunks::<16>().0.iter().enumerate() {
            for (&y, x) in frame.iter().zip(decode(i).into_iter().step_by(10)) {
                power += (y as f64).powi(2);
                err += (x as f64 * 32768. - y as f64).powi(2);
            }
        }
        let ratio = (err / power).sqrt();
        assert!(ratio < tol, "relative RMS error {ratio}");
    }
    #[test]
    fn op25_ambe() {
        let mut d = Synth::default();
        compare(
            AMBE_REF,
            |i| d.ambe([50 + i, 11, 20, 233, 62, 17, 6, 3, 5]),
            0.01,
        );
    }
    #[test]
    fn op25_imbe() {
        let input = b"101122122100120123301220222131103000331132120101233202130230223001223032"
            .map(|d| d - b'0');
        let bits = crate::p25::fec::imbe(&input).unwrap();
        let mut d = Synth::default();
        compare(IMBE_REF, |_| d.imbe(&bits), 0.001);
    }
    #[test]
    #[ignore = "single-threaded vocoder profile, run in release with --nocapture"]
    fn vocoder_bench() {
        use std::{hint::black_box, time::Instant};
        // Time complete 20 ms frames and individual synthesis steps.
        fn time(name: &str, mut step: impl FnMut(usize)) {
            for i in 0..128 {
                step(i);
            }
            let mut times = [0.; 3];
            for t in &mut times {
                let start = Instant::now();
                for i in 0..4096 {
                    step(i);
                }
                *t = start.elapsed().as_secs_f64() * 1e6 / 4096.;
            }
            times.sort_by(f64::total_cmp);
            println!("{name} median {:.3} us per frame", times[1]);
        }
        let input = b"101122122100120123301220222131103000331132120101233202130230223001223032"
            .map(|d| d - b'0');
        let bits = crate::p25::fec::imbe(&input).unwrap();
        let mut d = Synth::default();
        time("IMBE", |_| {
            black_box(d.imbe(black_box(&bits)));
        });
        let mut d = Synth::default();
        time("AMBE", |i| {
            black_box(d.ambe(black_box([50 + i % 9, 11, 20, 233, 62, 17, 6, 3, 5])));
        });
        let previous = d.prev.clone();
        d.ambe([52, 11, 20, 233, 62, 17, 6, 3, 5]);
        let next = d.prev.clone();
        time("voiced", |_| {
            let mut out = [0.; 160];
            Synth::voiced(black_box(&previous), black_box(&next), &mut out);
            black_box(out);
        });
        time("noise/FFT", |_| {
            let mut out = [0.; 160];
            d.unvoiced(black_box(&next), &mut out);
            black_box(out);
        });
        time("AMBE varying pitch/voicing", |i| {
            black_box(d.ambe(black_box([i % 120, (i * 7) % 32, 20, 233, 62, 17, 6, 3, 5])));
        });
    }
    #[test]
    fn pitch_range() {
        let mut d = Synth::default();
        for p in 0..120 {
            assert!(
                d.ambe([p, 31, 31, 511, 127, 31, 15, 15, 7])
                    .iter()
                    .all(|x| x.abs() <= 1.)
            );
        }
        let mut d = Synth::default();
        for p in 0u8..=255 {
            let mut bits = [1; 88];
            for i in 0..8 {
                bits[if i < 6 { i } else { i + 80 }] = (p >> (7 - i)) & 1;
            }
            assert!(d.imbe(&bits).iter().all(|x| x.abs() <= 1.));
        }
    }
}
