//! The rules runtime host: approved, running rules run against the site's sealed readings.
mod host;
mod model;
pub(crate) mod plans;

pub(crate) use host::Host;

use kyubi_rules_engine::plan::Policy;
use serde::Deserialize;
use std::path::Path;

/// The host's settings: the shipped file, or the site's `rules-runtime.toml` beside its
/// configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    /// Days of past readings a draft is replayed over (read by the draft replay).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the draft replay is the next step")
    )]
    pub(crate) replay_days: u32,
    /// The rules engine's bounds.
    pub(crate) policy: Policy,
    /// The file's text, which identifies these settings in what the engine seals.
    #[serde(skip)]
    pub(crate) text: String,
}

const SHIPPED: &str = include_str!("../../rules-runtime.toml");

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
