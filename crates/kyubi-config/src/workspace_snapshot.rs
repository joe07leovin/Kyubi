//! Read-only capture of existing reviewed workspace bundles and sealed mapping evidence.
//! No locator, repair, store, runtime activation or adapter implementation is owned here.
use kyubi_adapter_contract::{configuration::ConfigurationPolicy, connection_setup::SetupDraft};
use kyubi_core::{EdgeId, Hash32, LogId};
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeSet,
    io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// Existing version-one digest domain. Changing it would invalidate retained audit evidence.
const WORKSPACE_DOMAIN: &[u8] = b"\x73elvedge-workspace-revision-v1\0";
const INSTALLED_WORKSPACE_DOMAIN: &[u8] = b"kyubi-workspace-revision-v2\0";
fn invalid(message: &'static str) -> io::Error {
    io::Error::other(message)
}
/// Exact SHA-256 of captured bytes; never hashes a reparsed representation.
pub fn digest(bytes: &[u8]) -> String {
    Hash32::from_bytes(Sha256::digest(bytes).into()).to_string()
}
/// Existing workspace digest framing, shared with the original bundle writer.
pub fn revision_digest(mapping: &[u8], rules: Option<&[u8]>, collection: &[u8]) -> String {
    let mut hash = Sha256::new();
    #[derive(serde::Deserialize)]
    struct Version {
        version: u32,
    }
    let installed = serde_json::from_slice::<Version>(collection).is_ok_and(|v| v.version == 2);
    // Frozen v1 hashing accepts arbitrary bytes; actual loaders reject unknown envelopes.
    hash.update(if installed {
        INSTALLED_WORKSPACE_DOMAIN
    } else {
        WORKSPACE_DOMAIN
    });
    for part in [Some(mapping), rules, Some(collection)] {
        hash.update([u8::from(part.is_some())]);
        let bytes = part.unwrap_or_default();
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    }
    Hash32::from_bytes(hash.finalize().into()).to_string()
}
/// Compare existing legacy/workspace content binding with the sealed history record.
/// Legacy mapping-only bundles retain their original interpretation.
pub fn verify_provenance(
    name: &str,
    mapping_digest: &str,
    revision: Option<&str>,
    audit: Option<&SealedBundle>,
) -> io::Result<()> {
    match revision {
        Some(digest) if audit.is_some_and(|p| p.bundle == name && p.digest == digest) => Ok(()),
        Some(_) if audit.is_none() => Err(invalid(
            "workspace revision has no audit record; recover the pending import",
        )),
        Some(_) => Err(invalid(
            "workspace revision integrity does not match its sealed audit",
        )),
        None if audit.is_some_and(|p| p.bundle == name && p.digest != mapping_digest) => Err(
            invalid("workspace collection is missing or revision integrity failed"),
        ),
        None => Ok(()),
    }
}
/// The bundle a sealed mapping import names: its name and digest, as the caller read them from
/// the record that sealed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedBundle {
    /// The bundle's name.
    pub bundle: String,
    /// The digest it was sealed with.
    pub digest: String,
}
/// A bundle from its (name, digest), as a sealed import names it.
impl From<(String, String)> for SealedBundle {
    fn from((bundle, digest): (String, String)) -> Self {
        Self { bundle, digest }
    }
}
/// Last sealed mapping import, with the log identity it was independently read from.
pub struct MappingAudit {
    /// Actual manifest/chain identity.
    pub log: LogId,
    /// The bundle the last acknowledged import names, if it names one.
    pub bundle: Option<SealedBundle>,
}
/// Existing bundle directory derived only from the explicitly selected store path.
pub fn bundles_dir(store: &Path) -> PathBuf {
    let mut name = store.file_name().unwrap_or_default().to_os_string();
    name.push(".bundles");
    store.with_file_name(name)
}
fn pointer(dir: &Path, limit: NonZeroUsize) -> io::Result<String> {
    let bytes = crate::input::read_bounded(&dir.join("current"), limit)?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| invalid("Workspace pointer must be UTF-8"))?;
    let name = text.trim();
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return Err(invalid(
            "Workspace pointer names no safe bundle; restore it before continuing",
        ));
    }
    Ok(name.to_owned())
}
fn marker_present(path: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
#[derive(serde::Deserialize)]
struct CollectionEnvelope {
    version: u32,
    config_digest: String,
    #[serde(default)]
    component_settings: Vec<SetupDraft>,
    #[serde(default)]
    installed: Option<kyubi_adapter_contract::installed_sources::InstalledSources>,
}
/// Pinned, audited component requests; not evidence that any external runtime activated them.
pub struct VerifiedWorkspace {
    /// Immutable reviewed bundle identity.
    pub bundle: String,
    /// Exact mapping/rules/collection content digest sealed in history.
    pub revision: String,
    /// Credential-free component requests, left for their registered owners to validate.
    pub component_settings: Vec<SetupDraft>,
}
/// Capture an explicitly selected reviewed workspace. Missing/corrupt/unsealed evidence
/// is an error, never a legacy/default fallback. Normal legacy readers remain supported
/// by verify_provenance; this selection explicitly requests a reviewed collection.
/// Composition supplies a one-shot acknowledged audit reader. It is invoked only after
/// candidate files are captured, before provenance and final pending/pointer checks.
pub fn read_verified(
    store: &Path,
    base_configuration: &[u8],
    edge: &EdgeId,
    policy: &ConfigurationPolicy,
    read_audit: impl FnOnce() -> io::Result<Option<MappingAudit>>,
) -> io::Result<VerifiedWorkspace> {
    let dir = bundles_dir(store);
    let marker = dir.join("import.pending");
    if marker_present(&marker)? {
        return Err(invalid(
            "Workspace import is pending; recover it through Kyubi before starting the gateway",
        ));
    }
    let limit = policy.runtime.runtime_input_max_bytes;
    let name = pointer(&dir, limit)?;
    let folder = dir.join(&name);
    let collection = crate::input::read_bounded(&folder.join("collection.json"), limit)?;
    let mapping = crate::input::read_bounded(&folder.join("mapping.csv"), limit)?;
    let rules = match crate::input::read_bounded(&folder.join("site-rules.csv"), limit) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let revision = revision_digest(&mapping, rules.as_deref(), &collection);
    let audit =
        read_audit()?.ok_or_else(|| invalid("Reviewed workspace has no sealed mapping audit"))?;
    if &audit.log.edge != edge {
        return Err(invalid("Workspace audit belongs to a different collector"));
    }
    verify_provenance(
        &name,
        &digest(&mapping),
        Some(&revision),
        audit.bundle.as_ref(),
    )?;
    let envelope: CollectionEnvelope = serde_json::from_slice(&collection)
        .map_err(|_| invalid("Reviewed collection envelope is invalid"))?;
    if !matches!(envelope.version, 1 | 2)
        || envelope.config_digest != digest(base_configuration)
        || (envelope.version == 1 && envelope.installed.is_some())
        || (envelope.version == 2 && envelope.installed.is_none())
    {
        return Err(invalid(
            "Reviewed workspace configuration changed; review and apply it again in Kyubi",
        ));
    }
    if let Some(installed) = &envelope.installed {
        installed
            .validate(policy.admission)
            .map_err(|_| invalid("Reviewed installed-source section is invalid"))?;
    }
    let mut owners = BTreeSet::new();
    if !envelope
        .component_settings
        .iter()
        .all(|draft| owners.insert(&draft.adapter))
    {
        return Err(invalid(
            "Reviewed workspace has duplicate component identities",
        ));
    }
    if marker_present(&marker)? || pointer(&dir, limit)? != name {
        return Err(invalid(
            "Workspace changed during capture; retry after its import finishes",
        ));
    }
    Ok(VerifiedWorkspace {
        bundle: name,
        revision,
        component_settings: envelope.component_settings,
    })
}
