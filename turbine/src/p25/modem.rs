//! CQPSK downlink. All delay lines, the oscillator, and both tracking
//! loops persist across USB transfers. Input is signed, interleaved I/Q.
#[cfg(all(
    target_arch = "aarch64",
    target_feature = "neon",
    target_endian = "little"
))]
mod neon;
use num_complex::{Complex32 as C, Complex64};
use std::{
    f64::consts::{FRAC_PI_2, PI, TAU},
    sync::LazyLock,
};

// Keep the reference f32 coefficients but widen them once, outside
// the sample loop. Using the high OSC_BITS of phase bounds the index.
const OSC_BITS: u32 = 14;
const OSC_LEN: usize = 1 << OSC_BITS;
static OSC: LazyLock<Box<[Complex64; OSC_LEN]>> = LazyLock::new(|| {
    (0..OSC_LEN)
        .map(|i| {
            let (s, c) = (TAU * i as f64 / OSC_LEN as f64).sin_cos();
            Complex64::new(c as f32 as f64, s as f32 as f64)
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
        .try_into()
        .unwrap()
});
const N: usize = 81;
#[derive(Default)]
struct Mixer {
    #[cfg(all(
        target_arch = "aarch64",
        target_feature = "neon",
        target_endian = "little"
    ))]
    cycle: Option<neon::Cycle>,
    phase: u32,
    step: u32,
    decim: usize,
    count: usize,
    sum: C,
    ramp: C,
    carry: C,
    boxes: [[C; 5]; 3],
    sums: [C; 3],
    stage: usize,
}

impl Mixer {
    #[inline]
    fn integrate(
        &mut self,
        input: &[u8],
        osc: &[Complex64; OSC_LEN],
        mut sum: C,
        mut ramp: C,
        mut phase: u32,
    ) -> (C, C, u32) {
        #[cfg(all(
            target_arch = "aarch64",
            target_feature = "neon",
            target_endian = "little"
        ))]
        if let Some(cycle) = &mut self.cycle {
            let (sum, ramp) = cycle.accumulate(input, phase, self.step, osc, sum, ramp);
            let next = phase.wrapping_add(self.step.wrapping_mul((input.len() / 2) as u32));
            return (sum, ramp, next);
        }
        for pair in input.as_chunks::<2>().0 {
            // Match turbine-common's Q+jI convention through the mixer.
            let x = C::new(pair[1] as i8 as f32, pair[0] as i8 as f32);
            sum += product(x, osc[(phase >> (u32::BITS - OSC_BITS)) as usize]);
            ramp += sum;
            phase = phase.wrapping_add(self.step);
        }
        (sum, ramp, phase)
    }
}

pub struct Modem {
    mixer: Mixer,
    fir: [f32; N],
    hist: [C; N * 2],
    head: usize,
    timing: Timing,
    dibits: Vec<u8>,
}
#[derive(Default)]
struct Timing {
    tdma: bool,
    sps: f64,
    power: f64,
    clock: f64,
    drift: f64,
    offset: f64,
    prev: C,
    mid: C,
    last: C,
    half: bool,
}

impl Modem {
    pub fn new(rate: u32, offset: i64, tdma: bool) -> Self {
        let decim = (rate as usize / 200000).max(1);
        let fs = rate as f64 / (decim * 5) as f64;
        let step = (offset as f64 * 4294967296. / rate as f64).round() as i64 as u32;
        let fir = std::array::from_fn(|i| {
            let x = i as f64 - (N / 2) as f64;
            let angle = TAU * x / (N - 1) as f64;
            let w = 0.42 + 0.5 * angle.cos() + 0.08 * (2. * angle).cos();
            let a = TAU * 4800. / fs * x;
            if i == N / 2 {
                w as f32
            } else {
                (w * (a.sin() / a)) as f32
            }
        });
        Self {
            mixer: Mixer {
                #[cfg(all(
                    target_arch = "aarch64",
                    target_feature = "neon",
                    target_endian = "little"
                ))]
                cycle: neon::Cycle::new(step, decim),
                step,
                decim,
                ..Default::default()
            },
            fir,
            hist: [C::default(); 2 * N],
            head: 0,
            timing: Timing {
                tdma,
                sps: fs / if tdma { 6000. } else { 4800. },
                ..Default::default()
            },
            dibits: Vec::with_capacity(128),
        }
    }
    pub fn process(&mut self, mut iq: &[u8]) -> &[u8] {
        self.dibits.clear();
        let osc = &*OSC;
        let m = &mut self.mixer;
        let (mut phase, mut sum, mut ramp) = (m.phase, m.sum, m.ramp);
        while iq.len() >= 2 {
            let n = (m.decim - m.count).min(iq.len() / 2);
            let (input, rest) = iq.split_at(n * 2);
            iq = rest;
            (sum, ramp, phase) = m.integrate(input, osc, sum, ramp, phase);
            m.count += n;
            if m.count < m.decim {
                break;
            }
            // Triangular decimation with bounded integrators, then three
            // moving sums at ~200 kHz before the channel-select FIR.
            let mut z = ramp + m.carry;
            m.carry = sum * m.decim as f32 - ramp;
            sum = C::default();
            ramp = C::default();
            m.count = 0;
            for i in 0..3 {
                m.sums[i] += z - m.boxes[i][m.stage];
                m.boxes[i][m.stage] = z;
                z = m.sums[i];
            }
            m.stage += 1;
            if m.stage < 5 {
                continue;
            }
            m.stage = 0;
            self.hist[self.head] = z;
            self.hist[self.head + N] = z;
            self.head = (self.head + 1) % N;
            let h = &self.hist[self.head..self.head + N];
            let mut y = C::default();
            for i in 0..N / 2 {
                y += (h[i] + h[N - 1 - i]) * self.fir[i];
            }
            y += h[N / 2] * self.fir[N / 2];
            self.timing.sample(C::new(y.im, y.re), &mut self.dibits);
        }
        m.phase = phase;
        m.sum = sum;
        m.ramp = ramp;
        &self.dibits
    }
}
// Go computes each complex64 product in double precision and rounds
// once per component. Two rounded f32 products can move a marginal
// symbol across the decision boundary after the running sums.
#[inline]
fn product(a: C, b: Complex64) -> C {
    let (c, d) = (b.re, b.im);
    let (re, im) = (a.re as f64, a.im as f64);
    C::new(
        (-im).mul_add(d, re * c) as f32,
        re.mul_add(d, im * c) as f32,
    )
}
fn dot(a: C, b: C) -> f64 {
    a.re.mul_add(b.re, a.im * b.im) as f64
}
impl Timing {
    fn sample(&mut self, z: C, out: &mut Vec<u8>) {
        self.clock -= 1.;
        if self.clock <= 0. {
            let x = z + (self.last - z) * (-self.clock as f32);
            self.clock += (self.sps + self.drift) * 0.5;
            if self.half {
                self.mid = x;
            } else {
                // Gardner timing at two interpolated samples per symbol. Smooth
                // Phase II power so a weak symbol pair cannot saturate the loop.
                let mut power = dot(x, x) + dot(self.prev, self.prev);
                let (alpha, beta): (f64, f64) = if self.tdma {
                    self.power = 0.04f64.mul_add(power - self.power, self.power);
                    power = self.power;
                    (0.025, 0.0000625)
                } else {
                    (0.08, 0.00008)
                };
                let error = (dot(self.mid, self.prev - x) / (1e-12 + power)).clamp(-1., 1.);
                self.drift = beta
                    .mul_add(error, self.drift)
                    .clamp(-0.002 * self.sps, 0.002 * self.sps);
                self.clock = alpha.mul_add(error, self.clock);
                let diff = product(x, Complex64::new(self.prev.re as f64, -self.prev.im as f64));
                let angle = (diff.im as f64).atan2(diff.re as f64) - self.offset;
                let quadrant = (angle / FRAC_PI_2).floor();
                self.offset += 0.035 * (angle - (quadrant + 0.5) * PI / 2.);
                out.push([0, 1, 3, 2][(quadrant as i32 & 3) as usize]);
                self.prev = x;
            }
            self.half = !self.half;
        }
        self.last = z;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixer_preserves_reference_rounding() {
        let x = C::new(-127., 93.);
        for (i, &coefficient) in OSC.iter().enumerate() {
            let (s, c) = (TAU * i as f64 / 16384.).sin_cos();
            let (c, s) = (c as f32 as f64, s as f32 as f64);
            let expected = C::new((-127. * c - 93. * s) as f32, (93. * c - 127. * s) as f32);
            assert_eq!(product(x, coefficient), expected);
        }
    }

    #[test]
    fn arbitrary_usb_boundaries() {
        let input: Vec<_> = (0..400000).map(|i| (i * 17 + i / 7) as u8).collect();
        for tdma in [true, false] {
            let mut a = Modem::new(12000000, -1921250, tdma);
            let mut b = Modem::new(12000000, -1921250, tdma);
            let mut actual = vec![];
            for chunk in input.chunks(316) {
                actual.extend_from_slice(b.process(chunk));
            }
            assert_eq!(a.process(&input), actual);
        }
    }
}
