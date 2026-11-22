//! One watch: a measured value against its levels, which becomes the watch's level only after it
//! has held for the hold time (and is left only after the better level has held as long). A value
//! that could not be measured is never read as healthy: the level is `NotMeasured`, at once.
use crate::settings::Levels;

/// A watch's level.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Below attention.
    Ok,
    /// At or past attention: said.
    Attention,
    /// At or past short: load is shed.
    Short,
    /// Not measured, with why (never healthy).
    NotMeasured(String),
}

/// One watch.
#[derive(Debug, Clone)]
pub struct Watch {
    levels: Levels,
    higher_is_worse: bool,
    level: Level,
    /// A different level seen, and since when.
    pending: Option<(Level, u64)>,
}

impl Watch {
    /// A watch starting at `Ok`.
    pub fn new(levels: Levels, higher_is_worse: bool) -> Self {
        Self {
            levels,
            higher_is_worse,
            level: Level::Ok,
            pending: None,
        }
    }

    /// The current level.
    pub fn level(&self) -> &Level {
        &self.level
    }

    fn of(&self, value: f64) -> Level {
        let past = |limit: f64| {
            if self.higher_is_worse {
                value >= limit
            } else {
                value <= limit
            }
        };
        if past(self.levels.short) {
            Level::Short
        } else if past(self.levels.attention) {
            Level::Attention
        } else {
            Level::Ok
        }
    }

    /// Take one measurement at `now_ms` (elapsed time on this box, never a wall clock). Returns
    /// the new level when it changed.
    pub fn observe(&mut self, value: Result<f64, String>, now_ms: u64) -> Option<Level> {
        let seen = match value {
            Ok(v) if v.is_finite() => self.of(v),
            Ok(_) => Level::NotMeasured("the measurement is not a number".into()),
            Err(why) => Level::NotMeasured(why),
        };
        if seen == self.level {
            self.pending = None;
            return None;
        }
        // Not measured is said at once: waiting would read it as healthy meanwhile.
        if matches!(seen, Level::NotMeasured(_)) {
            self.level = seen.clone();
            self.pending = None;
            return Some(seen);
        }
        let since = match &self.pending {
            Some((level, since)) if *level == seen => *since,
            _ => {
                self.pending = Some((seen.clone(), now_ms));
                now_ms
            }
        };
        if now_ms.saturating_sub(since) >= self.levels.hold_ms {
            self.level = seen.clone();
            self.pending = None;
            return Some(seen);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn levels() -> Levels {
        Levels {
            attention: 80.0,
            short: 95.0,
            hold_ms: 1000,
            window_ms: None,
        }
    }

    #[test]
    fn a_level_counts_only_after_its_hold_and_a_spike_does_nothing() {
        let mut w = Watch::new(levels(), true);
        assert_eq!(w.observe(Ok(99.0), 0), None);
        assert_eq!(w.observe(Ok(10.0), 500), None); // the spike ends before its hold
        assert_eq!(w.observe(Ok(99.0), 600), None);
        assert_eq!(w.observe(Ok(99.0), 1599), None);
        assert_eq!(w.observe(Ok(99.0), 1600), Some(Level::Short));
        // Leaving takes as long: a dip shorter than the hold keeps it short.
        assert_eq!(w.observe(Ok(50.0), 2000), None);
        assert_eq!(w.observe(Ok(99.0), 2500), None);
        assert_eq!(w.observe(Ok(50.0), 2600), None);
        assert_eq!(w.observe(Ok(85.0), 3700), None); // attention now pending, not ok
        assert_eq!(w.observe(Ok(85.0), 4700), Some(Level::Attention));
        assert_eq!(w.level(), &Level::Attention);
    }

    #[test]
    fn lower_is_worse_for_free_disk_and_not_measured_is_never_healthy() {
        let mut disk = Watch::new(
            Levels {
                attention: 100.0,
                short: 10.0,
                hold_ms: 0,
                window_ms: None,
            },
            false,
        );
        assert_eq!(disk.observe(Ok(50.0), 0), Some(Level::Attention));
        assert_eq!(disk.observe(Ok(5.0), 1), Some(Level::Short));
        let said = disk.observe(Err("no /proc".into()), 2);
        assert_eq!(said, Some(Level::NotMeasured("no /proc".into())));
        assert_eq!(
            disk.observe(Ok(f64::NAN), 3),
            Some(Level::NotMeasured("the measurement is not a number".into()))
        );
        assert_eq!(disk.observe(Ok(500.0), 4), Some(Level::Ok));
    }
}
