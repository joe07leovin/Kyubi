//! The read side's settings: config/trend.toml, or a site copy beside the channel configuration.

use std::num::{NonZeroU32, NonZeroU64};

use serde::Deserialize;

/// The shipped defaults.
pub const SHIPPED: &str = include_str!("../../../config/trend.toml");
/// The file name of a site's own copy, beside the channel configuration.
pub const FILE: &str = "trend.toml";

/// One resolution: the bucket width and how many of the newest buckets are kept per signal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    /// Bucket width in seconds.
    pub seconds: NonZeroU32,
    /// Buckets kept per signal.
    pub keep: NonZeroU32,
}

/// What a query may ask for, and how many signals are followed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Most points per signal in one answer.
    pub max_points: NonZeroU32,
    /// Most signals in one query.
    pub max_signals_per_query: NonZeroU32,
    /// Most signals followed.
    pub max_signals: NonZeroU32,
    /// Longest range, in days.
    pub max_range_days: NonZeroU32,
}

/// The read side's settings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Resolutions, finest first.
    pub resolution: Vec<Resolution>,
    /// Query and size limits.
    pub limits: Limits,
}

/// The most buckets one signal may keep over all resolutions: bounds memory per signal.
const MAX_BUCKETS_PER_SIGNAL: u64 = 100_000;

impl Settings {
    /// The shipped defaults.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, String> {
        Self::parse(SHIPPED)
    }

    /// Settings from a site's file text.
    ///
    /// # Errors
    /// The text is not valid TOML of this shape, has no resolution, widths that do not grow, or
    /// more buckets per signal than the read side allows.
    pub fn parse(text: &str) -> Result<Self, String> {
        let settings: Self = toml::from_str(text).map_err(|e| format!("trend settings: {e}"))?;
        if settings.resolution.is_empty() {
            return Err("trend settings: name at least one resolution".into());
        }
        if settings
            .resolution
            .windows(2)
            .any(|pair| pair[1].seconds <= pair[0].seconds)
        {
            return Err("trend settings: each resolution must be wider than the one before".into());
        }
        let buckets: u64 = settings
            .resolution
            .iter()
            .map(|r| u64::from(r.keep.get()))
            .sum();
        if NonZeroU64::new(buckets).is_none_or(|b| b.get() > MAX_BUCKETS_PER_SIGNAL) {
            return Err(format!(
                "trend settings: at most {MAX_BUCKETS_PER_SIGNAL} buckets per signal over all resolutions"
            ));
        }
        Ok(settings)
    }

    /// The site's copy beside the channel configuration if there is one, else the shipped one.
    ///
    /// # Errors
    /// The site's copy cannot be read or is not valid.
    pub fn for_config(config: &std::path::Path) -> Result<Self, String> {
        let site = config.with_file_name(FILE);
        match std::fs::read_to_string(&site) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", site.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::shipped(),
            Err(e) => Err(format!("{}: {e}", site.display())),
        }
    }
}
