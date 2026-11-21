//! The context capability for sinks: how a delivery package declares it, the versions it
//! reports, and the keyed context documents it renders from sealed context snapshots. Speaks
//! the context contract; the delivery host (kyubi-sink-process) names no feature.

/// Layout-backed context documents for keyed and retained publication.
pub mod publication;

use kyubi_adapter_contract::adapter::AdapterManifest;
use kyubi_adapter_contract::adapter_versions::{PeerVersion, VersionRule};
use kyubi_context_contract::context_rows::{LABEL, VERSION};

/// Declare support only when the backend implements the neutral sealed context record.
///
/// # Errors
/// The manifest has no sink declaration.
pub fn enable(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Context);
    manifest.compatibility.speaks.push(VersionRule {
        label: LABEL.into(),
        accepted: vec![VERSION.into()],
        minimum: None,
        maximum: None,
    });
    Ok(())
}

/// The context version a backend that renders context reports with its peer versions.
pub fn speaks() -> Vec<PeerVersion> {
    vec![PeerVersion {
        label: LABEL.into(),
        version: Some(VERSION.into()),
    }]
}
