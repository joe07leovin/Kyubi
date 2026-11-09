//! Verified executable/artifact resolution. Policy and review remain application-owned.
use kyubi_core::{
    Hash32,
    adapter::{EntryPoint, InstalledAdapter, PackageLimits},
    installed_sources::{InstalledConnection, InstalledSources, RuntimeProfile, SourcePolicy},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// Source-owner seed for candidate generation only, never a live fallback.
pub const DEFAULTS: &str = include_str!("../../../config/source-process-defaults.toml");

/// One verified process launch; composition converts it into process infrastructure's spec.
pub struct Launch {
    /// Runtime configuration captured for ownership/provenance, absent for native entries.
    pub runtime: Option<RuntimeProfile>,
    /// Pinned package metadata.
    pub package: InstalledAdapter,
    /// Absolute executable, never resolved from PATH.
    pub executable: PathBuf,
    /// Fixed argv without shell expansion.
    pub arguments: Vec<OsString>,
    /// Exact captured connection and policy.
    pub connection: InstalledConnection,
}

/// Exact bounded fingerprint of a local executable; no launch or ambient lookup.
pub fn fingerprint(path: &Path, limit: NonZeroUsize) -> Result<String, String> {
    if !path.is_absolute() {
        return Err("Runtime executable must be an absolute path".into());
    }
    let bytes = crate::input::read_bounded(path, limit)
        .map_err(|_| "Cannot fingerprint runtime executable within its admission budget")?;
    Ok(Hash32::from_bytes(Sha256::digest(bytes).into()).to_string())
}

/// Validate all runtime pins, including profiles not currently selected for collection.
pub fn verify_runtimes(sources: &InstalledSources, limit: NonZeroUsize) -> Result<(), String> {
    for runtime in &sources.runtimes {
        runtime.validate()?;
        if fingerprint(Path::new(&runtime.executable), limit)? != runtime.sha256 {
            return Err(
                "Runtime executable changed since review; recapture and review its fingerprint"
                    .into(),
            );
        }
    }
    Ok(())
}

fn arguments(
    profile: &RuntimeProfile,
    artifact: &Path,
    policy: &SourcePolicy,
) -> Result<Vec<OsString>, String> {
    profile
        .arguments
        .iter()
        .map(|argument| {
            Ok(match argument.as_str() {
                "{artifact}" => artifact.as_os_str().to_owned(),
                "{request_bytes}" => policy.request_bytes.get().to_string().into(),
                "{response_bytes}" => policy.response_bytes.get().to_string().into(),
                "{json_depth}" => policy.json_depth.get().to_string().into(),
                other if other.starts_with('{') && other.ends_with('}') => {
                    return Err("Unknown runtime argument reference".into());
                }
                _ => argument.into(),
            })
        })
        .collect()
}

/// Resolve all installed sources from one verified package/runtime snapshot, never per observation.
pub fn resolve_all(
    state: &Path,
    sources: &InstalledSources,
    package_limits: PackageLimits,
    executable_limit: NonZeroUsize,
) -> Result<Vec<Launch>, String> {
    verify_runtimes(sources, executable_limit)?;
    let repository = crate::packages::DirectoryPackages::in_state(state, package_limits)?;
    let packages = repository.artifacts()?;
    sources
        .connections
        .iter()
        .map(|connection| {
            let (package, artifact) = packages
                .iter()
                .find(|(p, _)| {
                    p.manifest.id == connection.adapter
                        && p.manifest.version == connection.version
                        && p.digest == connection.digest
                })
                .ok_or("Pinned adapter package is unavailable")?;
            let (executable, mut argv) = match &package.manifest.entry {
                EntryPoint::Native { .. } => {
                    if connection.runtime.is_some() {
                        return Err("Native adapter does not use a runtime profile".into());
                    }
                    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
                    if !package.manifest.platforms.contains(&platform) {
                        return Err("Installed adapter does not support this host platform".into());
                    }
                    (artifact.clone(), Vec::new())
                }
                EntryPoint::Runtime { runtime, .. } => {
                    if connection.runtime.as_ref() != Some(runtime) {
                        return Err("Select the adapter's declared runtime profile".into());
                    }
                    let profile = sources
                        .runtimes
                        .iter()
                        .find(|p| &p.id == runtime)
                        .ok_or("Required runtime profile is unavailable")?;
                    (
                        PathBuf::from(&profile.executable),
                        arguments(profile, artifact, &connection.policy)?,
                    )
                }
            };
            let entry_args = match &package.manifest.entry {
                EntryPoint::Native { arguments, .. } | EntryPoint::Runtime { arguments, .. } => {
                    arguments
                }
            };
            argv.extend(entry_args.iter().map(OsString::from));
            Ok(Launch {
                runtime: connection
                    .runtime
                    .as_ref()
                    .and_then(|id| sources.runtimes.iter().find(|r| &r.id == id))
                    .cloned(),
                package: package.clone(),
                executable,
                arguments: argv,
                connection: connection.clone(),
            })
        })
        .collect()
}

/// Explicitly empty child environment: shared process infrastructure retains SystemRoot.
/// Secret/environment preparation must be declared before it is implemented, never inferred.
pub fn environment() -> BTreeMap<OsString, OsString> {
    BTreeMap::new()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn source_configuration_review_binds_exact_text_and_refuses_unsupported_requirements() {
        use kyubi_core::{
            adapter_source::{WireChannel, WireProtocol},
            connection_setup::SetupDraft,
            installed_sources::SourceCandidate,
        };
        let mut package: InstalledAdapter = serde_json::from_value(serde_json::json!({
            "digest":"11".repeat(32), "bytes":1, "manifest": {
                "format_version":1,"id":"independent-source","version":"1.0.0","publisher":"fixture",
                "contract":"source-v1","protocols":["fixture"],"platforms":["portable"],"resources":"signals","capabilities":["read"],
                "setup":{"id":"independent-source","label":"Fixture","description":"No device",
                    "fields":[{"id":"endpoint","label":"Endpoint","help":"Fixture","required":true,"max_bytes":128,"kind":{"type":"text"}}],"actions":[]},
                "entry":{"kind":"native","artifact":"source","arguments":[]},
                "files":[{"path":"source","sha256":"22".repeat(32),"bytes":1}]
            }
        })).unwrap();
        let candidate = SourceCandidate {
            version: 1,
            expected: "opening-head".into(),
            runtimes: vec![],
            connections: vec![InstalledConnection {
                id: "source-a".into(),
                adapter: package.manifest.id.clone(),
                version: package.manifest.version.clone(),
                digest: package.digest.clone(),
                runtime: None,
                enabled: true,
                settings: SetupDraft {
                    adapter: package.manifest.id.clone(),
                    values: BTreeMap::from([("endpoint".into(), "fixture://local".into())]),
                },
                channels: vec![WireChannel {
                    protocol: WireProtocol {
                        namespace: "fixture".into(),
                        code: 4,
                    },
                    address: "a".into(),
                    encoding: "u16be".into(),
                }],
                policy: crate::input::parse_toml(DEFAULTS).unwrap(),
            }],
        };
        let admission = crate::bootstrap_policy().unwrap().admission;
        let review = |text: &str, current: &str, package: &InstalledAdapter| {
            kyubi_integration::sources::review(
                &candidate,
                text,
                current,
                std::slice::from_ref(package),
                admission,
            )
        };
        let first = review("exact candidate", "opening-head", &package).unwrap();
        assert_ne!(
            first.digest,
            review("exact candidate\n", "opening-head", &package)
                .unwrap()
                .digest
        );
        assert!(review("exact candidate", "new-head", &package).is_err());
        let original = kyubi_integration::sources::origin(&candidate.connections[0], None).unwrap();
        let mut changed = candidate.connections[0].clone();
        changed.policy.interval_ms = std::num::NonZeroU64::new(321).unwrap();
        assert_ne!(
            original,
            kyubi_integration::sources::origin(&changed, None).unwrap()
        );
        let mut duplicate = candidate.clone();
        duplicate.connections.push(changed);
        assert!(
            duplicate
                .sources(String::new())
                .validate(admission)
                .is_err()
        );
        package.manifest.setup.fields[0].kind =
            kyubi_core::connection_setup::SetupValueKind::Reference;
        assert!(review("exact candidate", "opening-head", &package).is_err());
        package.manifest.setup.fields[0].kind = kyubi_core::connection_setup::SetupValueKind::Text;
        package.manifest.contract = "business-v1".into();
        assert!(review("exact candidate", "opening-head", &package).is_err());
    }

    #[test]
    fn source_configuration_requires_every_policy_field_and_checks_bounds() {
        let policy: SourcePolicy = crate::input::parse_toml(DEFAULTS).unwrap();
        let admission = crate::bootstrap_policy().unwrap().admission;
        policy.validate(admission).unwrap();
        let missing = DEFAULTS
            .lines()
            .filter(|l| !l.starts_with("reconnect_ms"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(crate::input::parse_toml::<SourcePolicy>(&missing).is_err());
        let mut bad = policy;
        bad.io_buffer_bytes = NonZeroUsize::new(bad.response_bytes.get() + 1).unwrap();
        assert!(bad.validate(admission).is_err());
    }

    #[test]
    fn source_configuration_runtime_pin_and_explicit_argv_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("runtime");
        std::fs::write(&exe, b"reviewed executable").unwrap();
        let budget = NonZeroUsize::new(1024).unwrap();
        let mut sources = InstalledSources {
            runtimes: vec![RuntimeProfile {
                id: "independent-runtime".into(),
                executable: exe.to_str().unwrap().into(),
                sha256: fingerprint(&exe, budget).unwrap(),
                arguments: vec![
                    "--file".into(),
                    "{artifact}".into(),
                    "{response_bytes}".into(),
                ],
            }],
            ..Default::default()
        };
        verify_runtimes(&sources, budget).unwrap();
        let policy: SourcePolicy = crate::input::parse_toml(DEFAULTS).unwrap();
        let argv = arguments(
            &sources.runtimes[0],
            Path::new("artifact with spaces"),
            &policy,
        )
        .unwrap();
        assert_eq!(argv[1], "artifact with spaces");
        assert_eq!(argv[2], OsString::from(policy.response_bytes.to_string()));
        sources.runtimes[0].arguments.push("{unknown}".into());
        assert!(arguments(&sources.runtimes[0], Path::new("artifact"), &policy).is_err());
        std::fs::write(&exe, b"replaced executable").unwrap();
        assert!(verify_runtimes(&sources, budget).is_err());
        std::fs::remove_file(&exe).unwrap();
        assert!(verify_runtimes(&sources, budget).is_err());
    }
}
