//! Run DSP inline while the receiver can keep up with the sample clock.
use std::time::Duration;

#[derive(Default)]
pub(crate) struct DecodeBudget {
    parallel_left: Duration,
    last_slow: bool,
}

impl DecodeBudget {
    pub fn parallel(&self) -> bool {
        !self.parallel_left.is_zero()
    }

    pub fn observe(&mut self, pairs: usize, rate: u32, elapsed: Duration) {
        // Leave 25% of the transfer interval for output and scheduling.
        // Ignore isolated delays, but react immediately to a full block
        // of backlog. Keep workers enabled for 250 ms of signal time.
        let period = Duration::from_secs_f64(pairs as f64 / f64::from(rate));
        let slow = elapsed >= period - period / 4;
        if (slow && self.last_slow) || elapsed >= period * 2 {
            self.parallel_left = Duration::from_millis(250);
        } else {
            self.parallel_left = self.parallel_left.saturating_sub(period);
        }
        self.last_slow = slow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallelism_tracks_signal_time() {
        let mut budget = DecodeBudget::default();
        assert!(!budget.parallel());
        budget.observe(120_000, 12_000_000, Duration::from_millis(11));
        assert!(!budget.parallel());
        budget.observe(120_000, 12_000_000, Duration::from_micros(7499));
        assert!(!budget.parallel());
        budget.observe(120_000, 12_000_000, Duration::from_micros(7500));
        assert!(!budget.parallel());
        budget.observe(120_000, 12_000_000, Duration::from_micros(7500));
        assert!(budget.parallel());
        for _ in 0..24 {
            budget.observe(20_000, 2_000_000, Duration::from_millis(1));
        }
        assert!(budget.parallel());
        budget.observe(20_000, 2_000_000, Duration::from_millis(1));
        assert!(!budget.parallel());
    }

    #[test]
    fn a_full_block_behind_uses_workers_immediately() {
        let mut budget = DecodeBudget::default();
        budget.observe(120_000, 12_000_000, Duration::from_millis(20));
        assert!(budget.parallel());
        budget.observe(600_000, 2_000_000, Duration::from_millis(1));
        assert!(!budget.parallel());
    }
}
