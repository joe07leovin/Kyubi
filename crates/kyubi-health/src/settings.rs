//! `health.toml`: the guard's levels, holds, shedding order and standby times. Every value is a
//! setting (rules.md 13); a file whose values contradict each other is refused whole.
use serde::Deserialize;

const SHIPPED: &str = include_str!("../health.toml");

/// Why settings were refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("health settings: {0}")]
pub struct Refused(pub String);

/// One watch's levels: `attention` is said, `short` sheds load. For a watch where higher is worse
/// `attention` is below `short`; for one where lower is worse (free disk) it is above.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Levels {
    /// The level that is said.
    pub attention: f64,
    /// The level that sheds load.
    pub short: f64,
    /// How long a level must hold before it counts (and before it is left).
    pub hold_ms: u64,
    /// The window a rate is measured over (CPU only).
    #[serde(default)]
    pub window_ms: Option<u64>,
}

/// The four watches.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watches {
    /// Resident memory, bytes.
    pub memory: Levels,
    /// CPU, percent of one core.
    pub cpu: Levels,
    /// Free bytes on the log's volume.
    pub disk: Levels,
    /// Records behind the log head, per engine.
    pub lag: Levels,
}

/// An engine's class: what may be done to it when the box is short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Never shed (the collector and the log).
    Keep,
    /// Slowed, never paused (rules, writes).
    Essential,
    /// Paused (maths, learning, documents, generator, exports).
    Deferrable,
}

impl From<Class> for kyubi_engine::Class {
    fn from(class: Class) -> Self {
        match class {
            Class::Keep => Self::Keep,
            Class::Essential => Self::Essential,
            Class::Deferrable => Self::Deferrable,
        }
    }
}

/// What is shed, in order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shed {
    /// Classes shed in this order.
    pub order: Vec<Class>,
    /// An essential engine's step interval is multiplied by this when slowed.
    pub slow_factor: u32,
}

/// The guard's own budget on the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Memory it may hold, bytes.
    pub memory_bytes: std::num::NonZeroU64,
    /// CPU it may use, ms per second.
    pub cpu_ms_per_s: std::num::NonZeroU32,
}

/// The warm standby's times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyTimes {
    /// How often the primary renews its lease.
    pub lease_ms: u64,
    /// How old a lease must be before the standby may take over.
    pub takeover_ms: u64,
}

/// The guard's settings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The watches.
    pub watch: Watches,
    /// The shedding order.
    pub shed: Shed,
    /// The guard's own budget.
    pub engine: Budget,
    /// The standby.
    pub standby: StandbyTimes,
    /// The engine bus's watchdog and shutdown bounds (`bus_times`).
    #[serde(default)]
    pub bus: Option<BusTimes>,
}

/// How long one engine call may run before it is said to be stuck, and how long shutdown waits
/// for an engine to finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusTimes {
    /// One call longer than this is said, with the engine's name.
    pub stall_ms: std::num::NonZeroU64,
    /// Shutdown waits this long for each engine's finish.
    pub finish_ms: std::num::NonZeroU64,
}

impl Settings {
    /// The shipped settings.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault, checked by a test).
    pub fn shipped() -> Result<Self, Refused> {
        Self::parse(SHIPPED)
    }

    /// The site's settings: `health.toml` beside its configuration, else the shipped ones.
    ///
    /// # Errors
    /// The site's file is present but cannot be read or is not valid.
    pub fn for_config(config: &std::path::Path) -> Result<Self, Refused> {
        let path = config.with_file_name("health.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                Self::parse(&text).map_err(|e| Refused(format!("{}: {}", path.display(), e.0)))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::shipped(),
            Err(e) => Err(Refused(format!("{}: {e}", path.display()))),
        }
    }

    /// The bus times: the site's, else the shipped ones (a site file written before them).
    ///
    /// # Errors
    /// The shipped file names none (a build fault, checked by a test).
    pub fn bus_times(&self) -> Result<BusTimes, Refused> {
        match self.bus {
            Some(times) => Ok(times),
            None => Self::shipped()?
                .bus
                .ok_or_else(|| Refused("the shipped health settings name no bus times".into())),
        }
    }

    /// Read and check a settings document.
    ///
    /// # Errors
    /// Not TOML, an unknown or missing field, or values that contradict each other.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let settings: Self = toml::from_str(text).map_err(|e| Refused(e.to_string()))?;
        settings.check()?;
        Ok(settings)
    }

    fn check(&self) -> Result<(), Refused> {
        let w = &self.watch;
        for (name, levels, higher_is_worse) in [
            ("memory", w.memory, true),
            ("cpu", w.cpu, true),
            ("disk", w.disk, false),
            ("lag", w.lag, true),
        ] {
            let ordered = if higher_is_worse {
                levels.attention < levels.short
            } else {
                levels.attention > levels.short
            };
            if !ordered
                || levels.attention < 0.0
                || levels.short < 0.0
                || !levels.attention.is_finite()
                || !levels.short.is_finite()
            {
                return Err(Refused(format!(
                    "{name}: attention must come before short ({}), both finite and not negative",
                    if higher_is_worse {
                        "attention below short"
                    } else {
                        "attention above short"
                    }
                )));
            }
            if levels.hold_ms == 0 {
                return Err(Refused(format!(
                    "{name}: a hold of 0 would act on one spike"
                )));
            }
            if (name == "cpu") != levels.window_ms.is_some() || levels.window_ms == Some(0) {
                return Err(Refused(format!(
                    "{name}: only cpu has a window, and it is above 0"
                )));
            }
        }
        if w.cpu.short > 100.0 {
            return Err(Refused("cpu: percent of one core is at most 100".into()));
        }
        let order = &self.shed.order;
        let mut seen = std::collections::BTreeSet::new();
        if order.is_empty()
            || order.contains(&Class::Keep)
            || !order.iter().all(|c| seen.insert(*c))
        {
            return Err(Refused(
                "shed.order lists essential and deferrable at most once each, never keep".into(),
            ));
        }
        if self.shed.slow_factor < 2 {
            return Err(Refused(
                "shed.slow_factor of 1 or 0 would not slow anything".into(),
            ));
        }
        let s = self.standby;
        if s.lease_ms == 0 || s.takeover_ms < s.lease_ms.saturating_mul(2) {
            return Err(Refused(
                "standby.takeover_ms must be at least two leases, so one late renewal is not a takeover".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_shipped_settings_hold_and_contradictions_are_refused() {
        let shipped = Settings::shipped().unwrap();
        // The bus times are shipped; a site file without them takes them.
        let times = shipped.bus_times().unwrap();
        assert!(times.finish_ms.get() < times.stall_ms.get() * 10);
        let without: String = SHIPPED.split("[bus]").next().unwrap().to_owned()
            + &SHIPPED[SHIPPED.find("[standby]").unwrap()..];
        assert_eq!(
            Settings::parse(&without).unwrap().bus_times().unwrap(),
            times
        );
        assert_eq!(
            shipped.shed.order,
            vec![Class::Deferrable, Class::Essential]
        );
        for (from, to) in [
            ("attention = 1073741824", "attention = 4294967296"),
            ("hold_ms = 30000\n\n# CPU", "hold_ms = 0\n\n# CPU"),
            ("short = 95", "short = 150"),
            ("attention = 5368709120", "attention = 1"),
            (
                "order = [\"deferrable\", \"essential\"]",
                "order = [\"keep\"]",
            ),
            (
                "order = [\"deferrable\", \"essential\"]",
                "order = [\"deferrable\", \"deferrable\"]",
            ),
            ("slow_factor = 4", "slow_factor = 1"),
            ("takeover_ms = 10000", "takeover_ms = 3000"),
            ("window_ms = 10000", "window_ms = 0"),
            ("[standby]", "surprise = 1\n[standby]"),
        ] {
            assert!(SHIPPED.contains(from), "{from}");
            let text = SHIPPED.replacen(from, to, 1);
            assert!(Settings::parse(&text).is_err(), "{to}");
        }
    }
}
