use std::{f64::consts::PI, sync::LazyLock};
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Priority {
    #[default]
    Normal,
    // PCM offset of the first 20 ms frame of a possible three-beep sequence.
    Onset(usize),
    Pending,
    Start,
    Live,
}

// Captured once on the confirmed alert frame, before routing copies.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct BroadcastPatch {
    pub origin: u32,
    pub members: Vec<u32>,
}

#[derive(Clone, Default)]
pub struct Audio {
    pub system: u32,
    pub group: u32,
    pub patch_from: Option<u32>,
    pub emergency: bool,
    pub priority: Priority,
    pub broadcast_patch: Option<Box<BroadcastPatch>>,
    pub tone_ids: [u8; 4],
    pub src: u32,
    pub freq: i64,
    pub samples: Vec<f32>,
}

// All five Opus rates fall on sixths of an 8 kHz sample.
static PHASES: LazyLock<[[f32; 24]; 6]> = LazyLock::new(|| {
    std::array::from_fn(|p| {
        let mut sum = 0.;
        let taps: [f32; 24] = std::array::from_fn(|i| {
            let x = i as f64 - 11. - p as f64 / 6.;
            let mut w = 0.5 + 0.5 * (PI * x / 12.).cos();
            if x != 0. {
                w *= (PI * x).sin() / (PI * x);
            }
            sum += w;
            w as f32
        });
        taps.map(|v| v / sum as f32)
    })
});
#[derive(Default)]
pub struct Resampler([f32; 24]);
impl Resampler {
    pub fn convert(&mut self, pcm: &[f32], rate: usize) -> Vec<f32> {
        let mut next = 0;
        let phases = &*PHASES;
        (0..pcm.len() * rate / 8000)
            .map(|i| {
                let tick = i * 48000 / rate;
                while next <= tick / 6 {
                    self.0.copy_within(1.., 0);
                    self.0[23] = pcm[next];
                    next += 1;
                }
                self.0
                    .iter()
                    .zip(phases[tick % 6])
                    .fold(0.0f32, |sum, (x, t)| x.mul_add(t, sum))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpolation_matches_go() {
        for rate in [8000, 12000, 16000, 24000, 48000] {
            let mut r = Resampler::default();
            for hz in [1000, 2000, 3000] {
                let omega = 2. * PI * hz as f64;
                let mut n = 0;
                let mut sum = 0.;
                for size in [320, 640, 1440] {
                    let samples: Vec<_> = (0..size)
                        .map(|i| (omega * i as f64 / 8000.).cos() as f32)
                        .collect();
                    let pcm = r.convert(&samples, rate);
                    assert_eq!(pcm.len(), size * rate / 8000);
                    for (i, x) in pcm.into_iter().enumerate() {
                        if n >= rate / 200 {
                            let expected = (omega * (i as f64 / rate as f64 - 12. / 8000.)).cos();
                            sum += (x as f64 - expected).powi(2);
                        }
                        n += 1;
                    }
                }
                assert!((sum / (n - rate / 200) as f64).sqrt() < 0.004);
            }
        }
    }
}
