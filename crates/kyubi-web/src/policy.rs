//! File-owned web budgets and preferences. No settings lookup in render/hot paths.
use serde::{Deserialize, Serialize};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
};
mod file;
pub use file::FilePolicy;

/// Immutable policy format version, not a deployment setting.
pub const VERSION: u32 = 1;
/// Owned bootstrap defaults, used only when a web policy has not been created.
pub const DEFAULTS: &str = include_str!("../../../config/web.toml");

/// Validated captured local-web policy, shared by file and browser review.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Exact document format version.
    pub version: u32,
    /// Local TCP port; zero asks the OS for an available port.
    pub port: u16,
    /// Maximum incoming body bytes.
    pub request_max_bytes: NonZeroUsize,
    /// Maximum encoded response bytes.
    pub response_max_bytes: NonZeroUsize,
    /// Bounded management admission queue.
    pub queue_capacity: NonZeroUsize,
    /// HTTP wait budget; expiry never implies cancellation of a mutation.
    pub request_timeout_ms: NonZeroU64,
    /// Session lifetime; restart invalidates all sessions.
    pub session_lifetime_seconds: NonZeroU64,
    /// Bootstrap attempts before restart is required.
    pub bootstrap_attempts: NonZeroUsize,
    /// Bounded catalogue and reference page size.
    pub page_records: NonZeroUsize,
    /// Maximum explicit selected identities, independent of catalogue cardinality.
    pub selection_records: NonZeroUsize,
    /// Maximum query text bytes.
    pub query_max_bytes: NonZeroUsize,
    /// Derived catalogue memory admission budget.
    pub catalogue_max_bytes: NonZeroUsize,
    /// Poll pending host jobs at this interval.
    pub poll_interval_ms: NonZeroU64,
    /// Observation refresh interval.
    pub refresh_interval_ms: NonZeroU64,
    /// Search input debounce interval.
    pub debounce_ms: NonZeroU64,
    /// Precompiled central theme selection.
    pub theme: String,
    /// Precompiled central density selection.
    pub density: String,
}
impl Policy {
    /// Parse without silent fallback on malformed existing policy.
    pub fn parse(text: &str) -> Result<Self, String> {
        let policy: Self = toml::from_str(text).map_err(|_| "Invalid web settings document")?;
        if policy.version != VERSION {
            return Err("Unsupported web settings version".into());
        }
        if !matches!(policy.theme.as_str(), "paper" | "ink")
            || !matches!(policy.density.as_str(), "comfortable" | "compact")
        {
            return Err("Choose a supported theme and density".into());
        }
        if policy.query_max_bytes > policy.request_max_bytes
            || policy.request_max_bytes > policy.response_max_bytes
        {
            return Err("Query, request and response budgets must be ordered".into());
        }
        Ok(policy)
    }
    /// Open bounded workspace policy or explicitly select bundled defaults for a new file.
    pub fn load(path: &Path, input_limit: NonZeroUsize) -> Result<Self, String> {
        match kyubi_fs::read_bounded(path, input_limit) {
            Ok(bytes) => {
                Self::parse(std::str::from_utf8(&bytes).map_err(|_| "Web settings must be UTF-8")?)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::parse(DEFAULTS),
            Err(_) => Err("Cannot read web settings; existing policy was not replaced".into()),
        }
    }
}
