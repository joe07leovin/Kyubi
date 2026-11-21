//! Adapter-owned per-source settings; channel identity is captured by the host.
use std::{collections::BTreeMap, sync::OnceLock};

/// Resource-context declaration for this implementation, not another adapter identity.
pub const SOURCE_SETUP_DECLARATION: &str = include_str!("source-setup.toml");

/// Optional requested channel values. None keeps native inheritance/automatic sizing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceReadSettings {
    /// Sampling request in milliseconds; zero requests every change.
    pub sampling_interval_ms: Option<u64>,
    /// Explicit server queue count; absent uses the connection's captured policy.
    pub queue_size: Option<u32>,
}
impl SourceReadSettings {
    /// Same declared primitive validation for file and terminal consumers.
    pub fn from_settings(values: &BTreeMap<String, String>) -> Result<Self, String> {
        static DECLARATION: OnceLock<
            Result<kyubi_adapter_contract::connection_setup::SetupAdapter, String>,
        > = OnceLock::new();
        let adapter = DECLARATION
            .get_or_init(|| {
                let declaration: kyubi_adapter_contract::connection_setup::SetupDeclaration =
                    kyubi_source_process::data::toml("source-setup.toml", SOURCE_SETUP_DECLARATION)
                        .map_err(|_| "Invalid source settings declaration")?;
                declaration.validate()?;
                Ok(declaration.adapter)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        adapter
            .validate_draft_details(&kyubi_adapter_contract::connection_setup::SetupDraft {
                adapter: adapter.id.clone(),
                values: values.clone(),
            })
            .map_err(|error| error.to_string())?;
        let sampling_interval_ms = values
            .get("sampling_interval_ms")
            .filter(|v| !v.is_empty())
            .map(|v| v.parse().map_err(|_| "Invalid sampling interval"))
            .transpose()?;
        let queue_size = values
            .get("queue_size")
            .filter(|v| !v.is_empty())
            .map(|v| v.parse().map_err(|_| "Invalid server queue count"))
            .transpose()?;
        Ok(Self {
            sampling_interval_ms,
            queue_size,
        })
    }
    /// Preserve requested values, rather than a server's revised rates.
    pub fn values(self) -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "sampling_interval_ms".into(),
                self.sampling_interval_ms
                    .map_or_else(String::new, |v| v.to_string()),
            ),
            (
                "queue_size".into(),
                self.queue_size.map_or_else(String::new, |v| v.to_string()),
            ),
        ])
    }
    /// Labelled changes for both revision review entry points.
    pub fn describe_changes(self, after: Self) -> Result<String, String> {
        if self == after {
            return Ok(String::new());
        }
        let display = |settings: Self| {
            BTreeMap::from([
                (
                    "sampling_interval_ms".into(),
                    settings
                        .sampling_interval_ms
                        .map_or_else(|| "inherit publishing interval".into(), |v| v.to_string()),
                ),
                (
                    "queue_size".into(),
                    settings
                        .queue_size
                        .map_or_else(|| "automatic".into(), |v| v.to_string()),
                ),
            ])
        };
        super::setup::describe_declared_changes(
            SOURCE_SETUP_DECLARATION,
            &display(self),
            &display(after),
        )
    }
}
