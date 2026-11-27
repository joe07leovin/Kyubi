//! Step 1: the normal range of a signal per operating state. Per state, a running mean and
//! spread (Welford), the lowest and highest; fixed size, whatever the history.

/// Running statistics of one signal in one state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    /// Readings seen.
    pub count: u64,
    /// Their mean.
    pub mean: f64,
    m2: f64,
    /// The lowest.
    pub low: f64,
    /// The highest.
    pub high: f64,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            count: 0,
            mean: 0.0,
            m2: 0.0,
            low: f64::INFINITY,
            high: f64::NEG_INFINITY,
        }
    }
}

impl Stats {
    /// Take one reading.
    pub fn add(&mut self, value: f64) {
        self.count += 1;
        let delta = value - self.mean;
        self.mean += delta / self.count as f64;
        self.m2 += delta * (value - self.mean);
        self.low = self.low.min(value);
        self.high = self.high.max(value);
    }

    /// Score a labelled reading without including that reading in the fitted band.
    pub fn outside_without(&self, value: f64, spreads: f64, warm_up: u64) -> Option<bool> {
        let n = self.count.checked_sub(1)?;
        if n < warm_up || n < 2 {
            return None;
        }
        let mean = self.mean - (value - self.mean) / n as f64;
        let m2 = (self.m2 - (value - self.mean) * (value - mean)).max(0.0);
        let spread = (m2 / (n - 1) as f64).sqrt().max(f64::EPSILON);
        Some((value - mean).abs() > spreads * spread)
    }

    /// The spread (sample standard deviation); zero below two readings.
    pub fn spread(&self) -> f64 {
        if self.count < 2 {
            0.0
        } else {
            (self.m2 / (self.count - 1) as f64).sqrt()
        }
    }
}

/// Where a reading falls against its state's range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The state has fewer readings than the warm-up.
    Learning,
    /// Inside the band.
    Normal,
    /// Outside the band.
    Outside,
}

/// One signal's ranges, one per operating state (at most `max_states`, more are counted).
#[derive(Debug, Clone, PartialEq)]
pub struct Ranges {
    states: Vec<(i64, Stats)>,
    max_states: usize,
    /// Readings in states beyond `max_states`, not kept.
    pub not_kept: u64,
}

impl Ranges {
    /// No state yet.
    pub fn new(max_states: usize) -> Self {
        Self {
            states: Vec::new(),
            max_states,
            not_kept: 0,
        }
    }

    /// Judge `value` in `state` against what was learned before it, then learn it.
    pub fn observe(&mut self, state: i64, value: f64, spreads: f64, warm_up: u64) -> Verdict {
        let at = match self.states.iter().position(|(s, _)| *s == state) {
            Some(at) => at,
            None if self.states.len() < self.max_states => {
                self.states.push((state, Stats::default()));
                self.states.len() - 1
            }
            None => {
                self.not_kept += 1;
                return Verdict::Learning;
            }
        };
        let stats = &mut self.states[at].1;
        let verdict = if stats.count < warm_up {
            Verdict::Learning
        } else if (value - stats.mean).abs() > spreads * stats.spread().max(f64::EPSILON) {
            Verdict::Outside
        } else {
            Verdict::Normal
        };
        stats.add(value);
        verdict
    }

    /// The learned range of each state, by state.
    pub fn states(&self) -> impl Iterator<Item = (i64, &Stats)> {
        self.states.iter().map(|(s, stats)| (*s, stats))
    }
}

/// The operating state a state signal's value means.
pub fn state_of(value: f64, above: Option<f64>) -> i64 {
    match above {
        Some(threshold) => i64::from(value > threshold),
        None => value.round().clamp(i64::MIN as f64, i64::MAX as f64) as i64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A two-state machine: stopped near 0, running near 50; each state learns its own band.
    #[test]
    fn a_two_state_machine_learns_one_range_per_state() {
        let mut ranges = Ranges::new(4);
        let wobble = |i: u32| f64::from(i % 7) * 0.1 - 0.3;
        for i in 0..1_000 {
            let running = (i / 100) % 2 == 1;
            let value = if running { 50.0 } else { 0.0 } + wobble(i);
            ranges.observe(i64::from(running), value, 4.0, 50);
        }
        let states: Vec<_> = ranges
            .states()
            .map(|(s, st)| (s, st.mean.round()))
            .collect();
        assert_eq!(states, vec![(0, 0.0), (1, 50.0)]);
        // 50 is normal when running, far outside when stopped; and the other way round.
        assert_eq!(ranges.observe(1, 50.1, 4.0, 50), Verdict::Normal);
        assert_eq!(ranges.observe(0, 50.1, 4.0, 50), Verdict::Outside);
        assert_eq!(ranges.observe(1, 0.0, 4.0, 50), Verdict::Outside);
        // A third state is learning until its warm-up.
        assert_eq!(ranges.observe(2, 7.0, 4.0, 50), Verdict::Learning);
    }

    #[test]
    fn states_beyond_the_cap_are_counted_not_kept() {
        let mut ranges = Ranges::new(2);
        for s in 0..5 {
            ranges.observe(s, 1.0, 4.0, 1);
        }
        assert_eq!(ranges.states().count(), 2);
        assert_eq!(ranges.not_kept, 3);
        assert_eq!(state_of(3.2, Some(1.0)), 1);
        assert_eq!(state_of(0.4, Some(1.0)), 0);
        assert_eq!(state_of(2.6, None), 3);
    }
}
