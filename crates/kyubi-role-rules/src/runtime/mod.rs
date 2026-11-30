//! The rules runtime host: approved, running rules run against the site's sealed readings.
mod formulas;
mod host;
pub(crate) mod live;
mod model;
pub(crate) mod plans;
pub(crate) mod replay;
pub(crate) mod standby;
pub(crate) mod trial;

pub(crate) use host::Host;

use kyubi_rules_engine::plan::Policy;
use serde::Deserialize;
use std::path::Path;

/// The host's settings: the shipped file, or the site's `rules-runtime.toml` beside its
/// configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    /// Days of past readings a draft is replayed over.
    pub(crate) replay_days: u32,
    /// How much is read back at once and in all.
    pub(crate) reads: Reads,
    /// A rule version's stored tests; a site file from before them takes the shipped ones.
    #[serde(default = "shipped_tests")]
    pub(crate) tests: Tests,
    /// The rules engine's bounds.
    pub(crate) policy: Policy,
    /// How much promotion exports, checks and receives; a site file from before it takes the
    /// shipped values.
    #[serde(default)]
    pub(crate) promotion: Option<Promotion>,
    /// The file's text, which identifies these settings in what the engine seals.
    #[serde(skip)]
    pub(crate) text: String,
}

/// How much the runtime and the rule book read back, in records.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reads {
    /// Records read from a log in one go.
    pub(crate) page_records: std::num::NonZeroU32,
    /// The rules log's most recent records read for the screen's live state.
    pub(crate) live_tail_records: u64,
    /// The raw log's most recent records a draft is replayed over, at most.
    pub(crate) replay_records: u64,
    /// Drafts whose replay is remembered, at most; a site file from before it takes the
    /// shipped value.
    #[serde(default)]
    pub(crate) replays_kept: Option<std::num::NonZeroUsize>,
}

/// How much promotion handles at once.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Promotion {
    /// Definition files exported, checked or compared in one go, at most.
    pub(crate) files: std::num::NonZeroUsize,
    /// Bytes exported in one go, at most.
    pub(crate) bytes: std::num::NonZeroUsize,
    /// Versions offered by central that may wait on this site for a decision, at most.
    pub(crate) waiting_from_central: std::num::NonZeroUsize,
}

/// The promotion bounds of [`settings`], else the shipped ones.
pub(crate) fn promotion(config: &Path) -> Promotion {
    #[expect(clippy::expect_used, reason = "the shipped file is checked by a test")]
    settings(config)
        .promotion
        .or(Settings::shipped().promotion)
        .expect("the shipped promotion bounds")
}

impl Reads {
    /// One page, as the log readers take it.
    pub(crate) fn page(self) -> kyubi_core::Limit {
        #[expect(clippy::expect_used, reason = "a nonzero u32 is always a valid page")]
        kyubi_core::Limit::new(self.page_records.get()).expect("a nonzero page")
    }
}

/// The bounds on a rule version's stored tests.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tests {
    /// Tests one version keeps, at most.
    pub(crate) cases: usize,
    /// Readings one test holds, at most.
    pub(crate) readings_per_case: usize,
    /// Readings copied from a real moment at once, at most.
    pub(crate) moment_readings: usize,
    /// The longest real moment that is copied, in milliseconds.
    pub(crate) moment_ms: i64,
}

fn shipped_tests() -> Tests {
    Settings::shipped().tests
}

/// The site's settings, else the shipped ones, for a reader that must not fail on them. A site
/// file that cannot be used is said once per run (not on every read), with why.
pub(crate) fn settings(config: &Path) -> Settings {
    Settings::load(config).unwrap_or_else(|error| {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!("rules runtime settings: {error:#}; the shipped settings are used");
        });
        Settings::shipped()
    })
}

/// The read bounds of [`settings`].
pub(crate) fn reads(config: &Path) -> Reads {
    settings(config).reads
}

const SHIPPED: &str = include_str!("../../rules-runtime.toml");
const SHIPPED_LIMITS: &str = include_str!("../../rules-engine-limits.toml");

/// The rules engine's declared budget on the engine bus.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EngineLimits {
    /// Resident memory it may hold, in bytes.
    pub(crate) memory_bytes: std::num::NonZeroU64,
    /// CPU it may use, in milliseconds per second of wall time.
    pub(crate) cpu_ms_per_s: std::num::NonZeroU32,
}

impl EngineLimits {
    /// The site's budget beside its configuration, else the shipped one.
    ///
    /// # Errors
    /// The site's file is present but not valid.
    pub(crate) fn load(config: &Path) -> anyhow::Result<kyubi_engine::Limits> {
        let path = config.with_file_name("rules-engine-limits.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SHIPPED_LIMITS.to_owned(),
            Err(e) => return Err(e.into()),
        };
        let limits: Self =
            toml::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        Ok(kyubi_engine::Limits {
            // Rules are slowed when the box is short, never paused.
            class: kyubi_engine::Class::Essential,
            memory_bytes: limits.memory_bytes,
            cpu_ms_per_s: limits.cpu_ms_per_s,
            // The rules engine opens no connections: it reads its logs through the bus.
            pools: Vec::new(),
        })
    }
}

impl Settings {
    /// The shipped settings.
    pub(crate) fn shipped() -> Self {
        #[expect(clippy::expect_used, reason = "the shipped file is checked by a test")]
        let mut settings: Self =
            toml::from_str(SHIPPED).expect("the shipped rules runtime settings");
        settings.text = SHIPPED.into();
        settings
    }

    /// The site's settings, else the shipped ones.
    ///
    /// # Errors
    /// The site's file is present but not valid, or its bounds are refused by the engine.
    pub(crate) fn load(config: &Path) -> anyhow::Result<Self> {
        let path = config.with_file_name("rules-runtime.toml");
        let settings: Self = match std::fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::shipped(),
            Err(e) => return Err(e.into()),
        };
        settings
            .policy
            .validate()
            .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_settings_are_valid_and_a_bad_site_file_is_refused() {
        Settings::shipped().policy.validate().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        assert_eq!(Settings::load(&config).unwrap().replay_days, 7);
        std::fs::write(
            dir.path().join("rules-runtime.toml"),
            SHIPPED.replace("tick_interval = 1000", "tick_interval = 0"),
        )
        .unwrap();
        assert!(Settings::load(&config).is_err());
        std::fs::write(dir.path().join("rules-runtime.toml"), "replay_days = 1\n").unwrap();
        assert!(Settings::load(&config).is_err());
    }
}
