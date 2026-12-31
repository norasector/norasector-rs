//! Optional review trigger. No tone is interpreted as emergency status.
use crate::audio::Priority;
use crate::{Audio, config::Band};

#[derive(Default)]
pub(super) struct Detector {
    pub priority: Cadence,
    pub marker: ChannelMarker,
    last: u64,
    source: u32,
    freq: i64,
    hz: u32,
    frames: u32,
    coded_marker: bool,
    missing: u32,
}

// The console sends an isolated ~480 ms, 687.5 Hz marker on a ten-second
// cadence. A busy channel can skip a marker. This is display-only evidence.
#[derive(Default)]
pub(super) struct ChannelMarker {
    candidate: Option<(u64, u32)>,
    first: u64,
    last: Option<(u64, u32)>,
}

impl ChannelMarker {
    pub fn tick(&mut self, now: u64, rate: u64) -> bool {
        // Let the tone end, even if the radio goes silent without a final frame.
        let Some((t, src)) = self.candidate else {
            return false;
        };
        if now.saturating_sub(t) < rate * 2 / 5 {
            return false;
        }
        self.candidate = None;
        if let Some((previous, source)) = self.last {
            let elapsed = t.saturating_sub(previous);
            let aligned = [10, 20]
                .iter()
                .any(|s| elapsed.abs_diff(rate * s) <= rate * 3 / 4);
            if aligned && source == src {
                self.last = Some((t, src));
                return true;
            }
            // An unrelated noise burst mustn't reset an established hold.
            if previous != self.first && elapsed < rate * 23 {
                return false;
            }
        }
        self.first = t;
        self.last = Some((t, src));
        false
    }

    pub fn timing(&self, now: u64, rate: u64) -> Option<(u64, u64)> {
        let (last, _) = self.last?;
        let quiet = now.saturating_sub(last);
        if self.first == last || quiet >= 23 * rate {
            return None;
        }
        Some((
            (now - self.first) * 1000 / rate + 360,
            (23 * rate - quiet) * 1000 / rate,
        ))
    }
}

// Separate from the general-purpose sustained-tone trigger. The reference
// dispatch sequence is three 1 kHz pulses about 260 ms long, 500 ms apart.
// Use the decoded 20 ms clock, including silence, independent of USB batches.
#[derive(Default)]
struct Pulses {
    count: u8,
    elapsed: u8,
    hits: u8,
    gap: u8,
    overlong: bool,
}

impl Pulses {
    fn step(&mut self, tone: bool, offset: usize) -> Priority {
        // Never count the tail of one long tone as a fresh first pulse.
        if self.overlong {
            self.overlong = tone;
            return Priority::Normal;
        }
        if self.hits != 0 {
            self.elapsed += 1;
            if tone && self.gap >= 2 {
                let valid = (9..=17).contains(&self.hits)
                    && (22..=28).contains(&self.elapsed)
                    && self.gap >= 5;
                self.count = if valid { self.count + 1 } else { 0 };
                self.elapsed = 0;
                self.hits = 0;
            }
        }
        if tone {
            self.gap = 0;
            self.hits += 1;
            if self.hits == 1 && self.count == 0 {
                return Priority::Onset(offset);
            }
        } else if self.hits > 0 {
            self.gap += 1;
            if self.gap == 2 && self.count == 2 && (9..=17).contains(&self.hits) {
                *self = Self::default();
                return Priority::Start;
            }
        }
        if self.hits > 17 {
            *self = Self {
                overlong: true,
                ..Default::default()
            };
        } else if self.elapsed >= 28 || (self.gap >= 2 && self.hits < 9) {
            *self = Self::default();
        }
        if self.hits == 0 {
            Priority::Normal
        } else {
            Priority::Pending
        }
    }
}

// Goertzel power in the exact 1 kHz bin. Reject speech, low-level noise and
// dual tones even if their strongest peak happens to be close to 1 kHz.
fn dispatch_tone(frame: &[f32], rate: usize) -> bool {
    let coeff = 2. * (std::f64::consts::TAU * 1000. / rate as f64).cos();
    let (mut q1, mut q2, mut energy) = (0., 0., 0.);
    for &x in frame {
        let x = f64::from(x);
        energy += x * x;
        (q1, q2) = (x + coeff * q1 - q2, q1);
    }
    let n = frame.len() as f64;
    energy > 0.0001 * n && 2. * (q1 * q1 + q2 * q2 - coeff * q1 * q2) >= 0.85 * n * energy
}

#[derive(Default)]
pub(super) struct Cadence {
    pulses: Pulses,
    last: u64,
    freq: i64,
    active: Option<(u32, u64)>,
}
impl Cadence {
    pub fn observe(&mut self, now: u64, band: Band, a: &Audio) -> Priority {
        let rate = u64::from(band.rate);
        if now.saturating_sub(self.last) > rate / 2 || a.freq != self.freq {
            *self = Self::default();
        }
        self.last = now;
        self.freq = a.freq;
        if let Some((src, until)) = self.active {
            if now < until && src == a.src {
                return Priority::Live;
            }
            self.active = None;
        }
        let mut status = Priority::Normal;
        let mut onset = None;
        for (i, frame) in a.samples.chunks_exact(band.output / 50).enumerate() {
            status = self
                .pulses
                .step(dispatch_tone(frame, band.output), i * frame.len());
            // A rejected pulse can be followed immediately by a new first
            // pulse, even within the same Phase I or Phase II batch.
            if let Priority::Onset(offset) = status {
                onset = Some(offset);
            }
            if status == Priority::Start {
                self.active = Some((a.src, now + 45 * rate));
                break;
            }
        }
        if let Some(offset) = onset
            && status == Priority::Pending
        {
            return Priority::Onset(offset);
        }
        status
    }
}

impl Detector {
    pub fn observe(&mut self, now: u64, band: Band, a: &Audio) -> Option<u32> {
        if now - self.last > u64::from(band.rate) / 3 || self.source != a.src || self.freq != a.freq
        {
            self.frames = 0;
        }
        self.last = now;
        self.source = a.src;
        self.freq = a.freq;
        let mut trigger = None;
        // Both vocoders emit multiples of 20 ms. Require 300 ms at one
        // frequency, and fire once until that sustained tone ends.
        for (index, frame) in a.samples.chunks_exact(band.output / 50).enumerate() {
            // AMBE encodes 687.5 Hz as tone 22. Use one observation per
            // 20 ms frame, even when both the code and audio are present.
            let code = a.tone_ids.get(index).copied().unwrap_or_default();
            let hz = if code == 22 {
                Some(687)
            } else {
                peak(frame, band.output)
            };
            let Some(hz) = hz else {
                // Up to one Phase II burst was missing inside observed
                // markers. Never count those frames as tone evidence.
                if code == 0 && self.frames != 0 && self.coded_marker && self.missing < 4 {
                    self.missing += 1;
                    continue;
                }
                self.frames = 0;
                continue;
            };
            let marker = hz.abs_diff(687) <= 8;
            if self.frames == 0
                || hz.abs_diff(self.hz) > 20
                || marker != (self.hz.abs_diff(687) <= 8)
            {
                self.frames = 0;
                self.hz = hz;
                self.coded_marker = false;
                self.missing = 0;
            }
            self.coded_marker |= code == 22;
            self.frames = self.frames.saturating_add(1);
            if self.frames == 15 {
                trigger = Some(self.hz);
            }
            if marker {
                if self.frames.saturating_add(self.missing) > 32 {
                    self.marker.candidate = None;
                } else if self.frames == 18 {
                    self.marker.candidate = Some((now, a.src));
                }
            }
        }
        trigger
    }
}

// Estimate the sinusoid using x[n-1]+x[n+1] = 2 cos(w) x[n].
// Confirm that a projection onto that frequency accounts for most
// of the energy. Decimate to the original 8 kHz range where possible.
fn peak(frame: &[f32], rate: usize) -> Option<u32> {
    let stride = rate / 8000;
    let mut energy = 0.;
    let mut cross = 0.;
    for i in (stride..frame.len() - stride).step_by(stride) {
        let x = f64::from(frame[i]);
        energy += x * x;
        cross += x * f64::from(frame[i - stride] + frame[i + stride]);
    }
    let len = frame.len() / stride - 2;
    if energy < 0.0001 * len as f64 {
        return None;
    }
    let cos = cross / (2. * energy);
    let omega = cos.acos();
    let hz = omega * (rate / stride) as f64 / std::f64::consts::TAU;
    if !(350.0..=3200.0).contains(&hz) {
        return None;
    }
    let (mut q1, mut q2) = (0., 0.);
    for i in (stride..frame.len() - stride).step_by(stride) {
        (q1, q2) = (f64::from(frame[i]) + 2. * cos * q1 - q2, q1);
    }
    let power = q1 * q1 + q2 * q2 - 2. * cos * q1 * q2;
    (2. * power >= 0.72 * energy * len as f64).then(|| hz.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;
    fn pulse(d: &mut Detector, b: Band, start: u64, src: u32, hz: f32, frames: usize) -> bool {
        let a = Audio {
            freq: start as i64,
            src,
            samples: (0..b.output / 50)
                .map(|i| 0.2 * (TAU * hz * i as f32 / b.output as f32).sin())
                .collect(),
            ..Default::default()
        };
        for n in 1..=frames {
            let now = start + n as u64 * 20;
            assert_eq!(d.priority.observe(now, b, &a), Priority::Normal);
            d.observe(now, b, &a);
            d.marker.tick(now, 1000);
        }
        d.marker.tick(start + 1100, 1000)
    }
    #[test]
    fn hold_survives_skipped_marker_and_expires_in_silence() {
        for output in [8000, 12000, 16000, 24000, 48000] {
            let b = Band {
                rate: 1000,
                center: 0,
                output,
            };
            let mut d = Detector::default();
            assert!(!pulse(&mut d, b, 100, 5, 687.5, 24));
            assert_eq!(d.marker.timing(1200, 1000), None);
            assert!(pulse(&mut d, b, 10026, 5, 687.5, 23));
            assert_eq!(d.marker.timing(12000, 1000), Some((11900, 21386)));
            assert!(!pulse(&mut d, b, 14000, 7, 443., 22));
            assert!(pulse(&mut d, b, 30020, 5, 687.5, 24));
            assert_eq!(d.marker.timing(53379, 1000), Some((53279, 1)));
            assert_eq!(d.marker.timing(53380, 1000), None);
            assert!(!pulse(&mut d, b, 60000, 5, 687.5, 25));
            assert_eq!(d.marker.timing(61100, 1000), None);
        }
    }
    #[test]
    fn digital_and_acoustic_marker_evidence_share_one_frame_clock() {
        let b = Band {
            rate: 1000,
            center: 0,
            output: 24000,
        };
        let mut d = Detector::default();
        for start in [0, 10000] {
            let mut triggers = 0;
            for step in 1..=6 {
                let mut a = Audio {
                    src: 5,
                    tone_ids: [22; 4],
                    samples: vec![0.; 4 * b.output / 50],
                    ..Default::default()
                };
                if start != 0 {
                    for (n, x) in a.samples.iter_mut().enumerate() {
                        *x = 0.2 * (TAU * 687.5 * n as f32 / b.output as f32).sin();
                    }
                    a.tone_ids[1] = 0;
                }
                if d.observe(start + step * 80, b, &a).is_some() {
                    triggers += 1;
                }
            }
            assert_eq!(triggers, 1);
            assert_eq!(d.frames, 24);
            assert_eq!(d.marker.tick(start + 1100, 1000), start == 10000);
        }
        assert!(d.marker.timing(12000, 1000).is_some());
    }
    #[test]
    fn coded_markers_allow_one_missing_burst_but_require_real_evidence() {
        let b = Band {
            rate: 1000,
            center: 0,
            output: 8000,
        };
        for (frames, missing, valid) in [
            (23, 1, true),
            (23, 4, true),
            (22, 5, false),
            (21, 4, false),
            (33, 4, false),
        ] {
            let mut d = Detector::default();
            for start in [0, 10000] {
                let mut a = Audio {
                    src: 7,
                    samples: vec![0.; 160],
                    ..Default::default()
                };
                for n in 0..frames {
                    a.tone_ids[0] = if (6..6 + missing).contains(&n) { 0 } else { 22 };
                    d.observe(start + n * 20, b, &a);
                }
                assert_eq!(d.marker.tick(start + 1200, 1000), start != 0 && valid);
            }
        }
    }
    #[test]
    fn unrelated_tones_do_not_hold_the_air() {
        let b = Band {
            rate: 1000,
            center: 0,
            output: 24000,
        };
        for (hz, n, gap, src) in [
            (687.5, 24, 5000, 5),
            (687.5, 24, 10000, 7),
            (687.5, 17, 10000, 5),
            (687.5, 35, 10000, 5),
            (875., 24, 10000, 5),
            (469., 24, 10000, 5),
        ] {
            let mut d = Detector::default();
            assert!(!pulse(&mut d, b, 0, 5, 687.5, 24));
            assert!(!pulse(&mut d, b, gap, src, hz, n));
            assert_eq!(d.marker.timing(gap + 1500, 1000), None);
        }
    }
    #[test]
    fn three_pulses_confirm_once_and_only_follow_this_transmission() {
        for output in [8000, 12000, 16000, 24000, 48000] {
            let b = Band {
                rate: 1000,
                center: 0,
                output,
            };
            for (hz, spacing, width, count, valid) in [
                (1000., 25, 13, 3, true),
                (1000., 25, 13, 2, false),
                (1000., 25, 7, 3, false),
                (1000., 19, 13, 3, false),
                (1000., 31, 13, 3, false),
                (688., 25, 13, 3, false),
                (1000., 140, 120, 1, false),
            ] {
                let mut c = Cadence::default();
                let mut a = Audio {
                    freq: 1,
                    src: 7,
                    samples: vec![0.; output / 50],
                    ..Default::default()
                };
                let mut starts = 0;
                for i in 0..130 {
                    let tone = i / spacing < count && i % spacing < width;
                    for (n, x) in a.samples.iter_mut().enumerate() {
                        *x = if tone {
                            0.25 * (TAU * hz * n as f32 / output as f32).sin()
                        } else {
                            0.
                        };
                    }
                    let status = c.observe(20 * i, b, &a);
                    if status == Priority::Start {
                        starts += 1;
                    }
                    if valid && i == 0 {
                        assert_eq!(status, Priority::Onset(0));
                    }
                    if valid && (1..64).contains(&i) {
                        assert_eq!(status, Priority::Pending);
                    }
                    if valid && i > 64 {
                        assert_eq!(status, Priority::Live);
                    }
                    if width == 120 && i >= 18 {
                        assert_eq!(status, Priority::Normal);
                    }
                }
                assert_eq!(starts, u32::from(valid));
                if valid {
                    a.src = 8;
                    assert_eq!(c.observe(2600, b, &a), Priority::Normal);
                    for (freq, now, until) in [(2, 2620, 5000), (1, 3200, 5000), (1, 3220, 3220)] {
                        c.active = Some((8, until));
                        a.freq = freq;
                        assert_eq!(c.observe(now, b, &a), Priority::Normal);
                    }
                }
            }
        }
    }
    #[test]
    fn sustained_stable_tone_only_once_per_burst_at_all_output_rates() {
        for output in [8000, 12000, 16000, 24000, 48000] {
            let b = Band {
                rate: 1000,
                center: 0,
                output,
            };
            let mut d = Detector::default();
            let signal = |hz: f32| Audio {
                samples: (0..output / 10)
                    .map(|i| 0.25 * (TAU * hz * i as f32 / output as f32).sin())
                    .collect(),
                ..Default::default()
            };
            let mut a = signal(987.);
            for t in [100, 200, 700, 800] {
                assert!(d.observe(t, b, &a).is_none());
            }
            assert_eq!(d.observe(900, b, &a), Some(987));
            assert!(d.observe(1000, b, &a).is_none());
            a.samples.fill(0.);
            assert!(d.observe(1100, b, &a).is_none());
            for i in 12..20 {
                assert!(
                    d.observe(i * 100, b, &signal(if i % 2 == 0 { 900. } else { 1300. }))
                        .is_none()
                );
            }
        }
    }
}
