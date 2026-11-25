//! Package-owned extraction. Source bytes are never modified or executed.
use kyubi_adapter_contract::{
    adapter::AdapterManifest, adapter_source::SourceFailure, connection_setup::SetupAdapter,
};
use kyubi_names::{Extracted, Limits};
/// Package-owned fields; no collection or write capability.
pub fn setup() -> Result<SetupAdapter, String> {
    kyubi_package_data::toml(
        "setup.toml",
        include_str!("../../../connectors/kyubi-plcopen-names/setup.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Explicit extraction budgets from adjacent policy data.
pub fn limits() -> Result<Limits, String> {
    kyubi_package_data::toml(
        "policy.toml",
        include_str!("../../../connectors/kyubi-plcopen-names/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Native inventory through the shared package constructor.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_names::manifest(setup()?, path, sha256, bytes, env!("CARGO_PKG_VERSION"))
}
/// Extract literal declarations from this documented source layout.
pub fn extract(text: &str, limits: Limits) -> Result<Extracted, SourceFailure> {
    let profile: kyubi_names::profile::Xml = kyubi_package_data::toml(
        "profile.toml",
        include_str!("../../../connectors/kyubi-plcopen-names/profile.toml"),
    )
    .map_err(|_| SourceFailure::Configuration)?;
    kyubi_names::profile::extract(text, profile, limits)
}
