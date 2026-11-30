//! Verified executable/artifact resolution. Policy and review remain application-owned.
use kyubi_adapter_contract::{
    adapter::{EntryPoint, InstalledAdapter, PackageLimits},
    installed_sources::{InstalledConnection, InstalledSources, RuntimeProfile, SourcePolicy},
};
use kyubi_core::Hash32;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// Source-owner seed for candidate generation only, never a live fallback.
pub const DEFAULTS: &str = include_str!("../../../config/source-process-defaults.toml");
/// Shipped hosting of every source package (`config/source-host.toml`).
pub const SOURCE_HOST: &str = include_str!("../../../config/source-host.toml");
/// File name a site uses, in the state folder, to replace [`SOURCE_HOST`].
pub const SOURCE_HOST_FILE: &str = "source-host.toml";

/// How the program hosts every source package.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceHost {
    /// The last bytes of a package's error output kept and shown beside a failure.
    pub kept_output_bytes: std::num::NonZeroUsize,
}

/// The site's source hosting (`site`, the text of its own file) or the shipped one.
/// # Errors
/// The text is not valid source-host settings.
pub fn source_host(site: Option<&str>) -> Result<SourceHost, crate::input::TomlInputError> {
    crate::input::parse_toml(site.unwrap_or(SOURCE_HOST))
}

/// One verified process launch; composition converts it into process infrastructure's spec.
pub struct Launch {
    /// Authenticated text overrides for this exact package.
    pub data_environment: BTreeMap<OsString, OsString>,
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
    /// The package's files and its runtime, checked again right before every start.
    pub checked: Vec<kyubi_fs::PinnedFile>,
}

/// Verified invocation of one package capability; no live source is fabricated
/// for setup, browsing or history resolution.
pub struct PackageLaunch {
    /// Authenticated text overrides for this exact package.
    pub data_environment: BTreeMap<OsString, OsString>,
    /// Immutable package receipt whose files were reverified.
    pub package: InstalledAdapter,
    /// Absolute native artifact or pinned runtime executable.
    pub executable: PathBuf,
    /// Reviewed arguments expanded with this invocation's captured budgets.
    pub arguments: Vec<OsString>,
    /// The package's files and its runtime, checked again right before every start.
    pub checked: Vec<kyubi_fs::PinnedFile>,
}

/// Resolve an exact captured package/runtime pin independently of its capability.
pub fn resolve_instance(
    state: &Path,
    instance: &kyubi_adapter_contract::adapter_capabilities::PackageInstance,
    package_limits: PackageLimits,
    executable_limit: NonZeroUsize,
) -> Result<PackageLaunch, String> {
    let (package, artifact) = pinned(
        state,
        &instance.adapter,
        &instance.version,
        &instance.digest,
        package_limits,
    )?;
    if let Some(runtime) = &instance.runtime_profile {
        runtime.validate().map_err(|error| error.to_string())?;
        if fingerprint(Path::new(&runtime.executable), executable_limit)? != runtime.sha256 {
            return Err("Runtime executable changed since review".into());
        }
    }
    let (executable, arguments) = invocation(
        &package,
        &artifact,
        instance.runtime_profile.as_ref(),
        &instance.policy,
    )?;
    Ok(PackageLaunch {
        data_environment: data_environment(&package, &artifact)?,
        checked: checked_files(
            &package,
            &artifact,
            instance.runtime_profile.as_ref(),
            executable_limit,
            package_limits.copy_chunk_bytes,
        )?,
        package,
        executable,
        arguments,
    })
}

fn pinned(
    state: &Path,
    adapter: &str,
    version: &str,
    digest: &str,
    package_limits: PackageLimits,
) -> Result<(InstalledAdapter, PathBuf), String> {
    let repository = crate::packages::DirectoryPackages::in_state(state, package_limits)?;
    repository
        .artifacts()?
        .into_iter()
        .find(|(package, _)| {
            package.manifest.id == adapter
                && package.manifest.version == version
                && package.digest == digest
        })
        .ok_or_else(|| "Pinned adapter package is unavailable".into())
}

/// Resolve an exact pinned native package that takes no host-expanded
/// arguments (the gateway's write and intake packages). Its bytes are
/// reverified; nothing is launched.
pub fn resolve_native(
    state: &Path,
    adapter: &str,
    version: &str,
    digest: &str,
    package_limits: PackageLimits,
) -> Result<PackageLaunch, String> {
    let (package, artifact) = pinned(state, adapter, version, digest, package_limits)?;
    let EntryPoint::Native { arguments, .. } = &package.manifest.entry else {
        return Err("Gateway packages are native executables".into());
    };
    if arguments.iter().any(|argument| argument.contains('{')) {
        return Err("Gateway packages take no host-expanded arguments".into());
    }
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    if !package.manifest.platforms.contains(&platform) {
        return Err("Installed adapter does not support this host platform".into());
    }
    let executable = artifact
        .canonicalize()
        .map_err(|error| format!("{}: {error}", artifact.display()))?;
    Ok(PackageLaunch {
        data_environment: data_environment(&package, &artifact)?,
        checked: checked_files(
            &package,
            &artifact,
            None,
            NonZeroUsize::MIN,
            package_limits.copy_chunk_bytes,
        )?,
        arguments: arguments.iter().map(OsString::from).collect(),
        package,
        executable,
    })
}

fn invocation(
    package: &InstalledAdapter,
    artifact: &Path,
    runtime: Option<&RuntimeProfile>,
    policy: &SourcePolicy,
) -> Result<(PathBuf, Vec<OsString>), String> {
    // Verified artifacts must also be usable by runtimes that do not opt into
    // Windows long paths themselves. This preserves the extended-length prefix.
    let artifact = artifact
        .canonicalize()
        .map_err(|error| format!("{}: {error}", artifact.display()))?;
    let artifact = artifact.as_path();
    // Delivery frames are declared by the pinned package, independently of
    // source read/recovery admission. Only the shared invocation tokens are used.
    let mut policy = policy.clone();
    if let Some(sink) = &package.manifest.sink {
        policy.request_bytes = sink.policy.request_bytes;
        policy.response_bytes = sink.policy.response_bytes;
        policy.json_depth = sink.policy.json_depth;
    }
    let (executable, mut argv, entry) = match &package.manifest.entry {
        EntryPoint::Native { arguments, .. } => {
            if runtime.is_some() {
                return Err("Native adapter does not use a runtime profile".into());
            }
            let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
            if !package.manifest.platforms.contains(&platform) {
                return Err("Installed adapter does not support this host platform".into());
            }
            (artifact.to_owned(), Vec::new(), arguments)
        }
        EntryPoint::Runtime {
            runtime: required,
            arguments: entry,
            ..
        } => {
            let profile = runtime
                .filter(|p| &p.id == required)
                .ok_or("Required runtime profile is unavailable")?;
            (
                PathBuf::from(&profile.executable),
                arguments(&profile.arguments, artifact, &policy)?,
                entry,
            )
        }
    };
    argv.extend(arguments(entry, artifact, &policy)?);
    Ok((executable, argv))
}

/// Every file of a pinned package, and the runtime that runs it, as reviewed: a start checks
/// them again right before it spawns, however long after resolution that is. The entry file
/// keeps the spelling the start uses, so the start can run the checked open file itself.
fn checked_files(
    package: &InstalledAdapter,
    artifact: &Path,
    runtime: Option<&RuntimeProfile>,
    executable_limit: NonZeroUsize,
    chunk: NonZeroUsize,
) -> Result<Vec<kyubi_fs::PinnedFile>, String> {
    let artifact = artifact
        .canonicalize()
        .map_err(|error| format!("{}: {error}", artifact.display()))?;
    // Only the names of a path count ("./bin/x" is "bin/x"): a `.` joined onto a Windows
    // long path would name nothing, and would pop one folder too many here.
    // A `..`, a root or a drive in a package path is refused, never dropped: it would name a
    // file outside the package.
    let names = |path: &str| -> Result<Vec<std::ffi::OsString>, String> {
        Path::new(path)
            .components()
            .filter_map(|part| match part {
                std::path::Component::Normal(name) => Some(Ok(name.to_owned())),
                std::path::Component::CurDir => None,
                _ => Some(Err(format!("Package path {path} leaves the package"))),
            })
            .collect()
    };
    let entry = names(package.manifest.entry.artifact())?;
    let mut root = artifact.clone();
    for _ in &entry {
        root.pop();
    }
    let mut checked = package
        .manifest
        .files
        .iter()
        .map(|file| {
            let parts = names(&file.path)?;
            let path = if parts == entry {
                artifact.clone()
            } else {
                parts
                    .iter()
                    .fold(root.clone(), |path, part| path.join(part))
            };
            Ok(kyubi_fs::PinnedFile {
                path,
                sha256: file.sha256.clone(),
                limit: usize::try_from(file.bytes)
                    .ok()
                    .and_then(|bytes| NonZeroUsize::new(bytes.max(1)))
                    .ok_or("Package file size overflow")?,
                named: None,
                chunk,
                memo: kyubi_fs::Memo::default(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    if let Some(runtime) = runtime {
        // A runtime is often reached through a link: pinned by the file it names.
        checked.push(
            kyubi_fs::PinnedFile::resolved(
                Path::new(&runtime.executable),
                runtime.sha256.clone(),
                executable_limit,
                chunk,
            )
            .map_err(|error| format!("{}: {error}", runtime.executable))?,
        );
    }
    Ok(checked)
}

/// Exact bounded fingerprint of a local executable; no launch or ambient lookup.
pub fn fingerprint(path: &Path, limit: NonZeroUsize) -> Result<String, String> {
    if !path.is_absolute() {
        return Err("Runtime executable must be an absolute path".into());
    }
    let bytes = crate::input::read_bounded(path, limit).map_err(|error| {
        format!(
            "Cannot fingerprint runtime executable {}: {error}",
            path.display()
        )
    })?;
    Ok(Hash32::from_bytes(Sha256::digest(bytes).into()).to_string())
}

/// Validate all runtime pins, including profiles not currently selected for collection.
pub fn verify_runtimes(sources: &InstalledSources, limit: NonZeroUsize) -> Result<(), String> {
    for runtime in &sources.runtimes {
        runtime.validate().map_err(|error| error.to_string())?;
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
    arguments: &[String],
    artifact: &Path,
    policy: &SourcePolicy,
) -> Result<Vec<OsString>, String> {
    arguments
        .iter()
        .map(|argument| {
            Ok(match argument.as_str() {
                "{artifact}" => artifact.as_os_str().to_owned(),
                "{artifact_absolute}" => absolute_spelling(artifact).into_os_string(),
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

// Some runtimes require an ordinary absolute argument even when the verified
// artifact uses Windows extended-length spelling. Selection belongs to the
// reviewed runtime profile, never to language or adapter identity.
fn absolute_spelling(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut components = path.components();
        if let Some(Component::Prefix(prefix)) = components.next() {
            let ordinary = match prefix.kind() {
                Prefix::VerbatimDisk(drive) => {
                    Some(PathBuf::from(format!("{}:", char::from(drive))))
                }
                Prefix::VerbatimUNC(server, share) => {
                    let mut root = PathBuf::from(r"\\");
                    root.push(server);
                    root.push(share);
                    Some(root)
                }
                _ => None,
            };
            if let Some(mut ordinary) = ordinary {
                // RootDir must remain attached to the drive/UNC prefix.
                for component in components {
                    ordinary.push(component.as_os_str());
                }
                return ordinary;
            }
        }
    }
    path.to_owned()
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
            let runtime = connection
                .runtime
                .as_ref()
                .map(|id| {
                    sources
                        .runtimes
                        .iter()
                        .find(|r| &r.id == id)
                        .ok_or("Required runtime profile is unavailable")
                })
                .transpose()?;
            let (executable, argv) = invocation(package, artifact, runtime, &connection.policy)?;
            Ok(Launch {
                checked: checked_files(
                    package,
                    artifact,
                    runtime,
                    executable_limit,
                    package_limits.copy_chunk_bytes,
                )?,
                data_environment: data_environment(package, artifact)?,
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

/// Explicit package-owned temporary location, without inheriting host secrets,
/// proxies or a user's temporary path. Process infrastructure retains SystemRoot.
pub fn environment(temporary: &Path) -> Result<BTreeMap<OsString, OsString>, String> {
    if !temporary.is_absolute()
        || std::fs::symlink_metadata(temporary)
            .is_ok_and(|metadata| !metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return Err("Package temporary location must be an absolute regular directory".into());
    }
    kyubi_fs::create_dir_durable(temporary)
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    kyubi_fs::private_directory(temporary)
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    let temporary = temporary
        .canonicalize()
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    Ok(["TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .map(|key| (key.into(), temporary.as_os_str().to_owned()))
        .collect())
}

/// Build the child envelope exclusively from the already verified inventory.
pub fn data_environment(
    package: &InstalledAdapter,
    artifact: &Path,
) -> Result<BTreeMap<OsString, OsString>, String> {
    let mut environment = BTreeMap::new();
    if package.manifest.data.is_empty() {
        return Ok(environment);
    }
    let mut root = artifact.to_owned();
    for _ in Path::new(package.manifest.entry.artifact()).components() {
        root.pop();
    }
    let mut files = BTreeMap::new();
    for (key, path) in &package.manifest.data {
        let file = package
            .manifest
            .files
            .iter()
            .find(|f| &f.path == path)
            .ok_or("Runtime data file missing from inventory")?;
        files.insert(
            key,
            kyubi_fs::PinnedText {
                path: root.join(path),
                sha256: file.sha256.clone(),
                bytes: NonZeroUsize::new(
                    usize::try_from(file.bytes).map_err(|_| "Runtime data size overflow")?,
                )
                .ok_or("Empty runtime document")?,
            },
        );
    }
    environment.insert(
        kyubi_fs::TEXT_PINS_ENV.into(),
        serde_json::to_string(&files)
            .map_err(|_| "Cannot encode runtime data pins")?
            .into(),
    );
    Ok(environment)
}

/// Select one document declared by active packages, refusing conflicting choices.
/// Uses the same inventory verification and pinned file read as child profiles.
pub fn selected_document(
    state: &Path,
    sources: &InstalledSources,
    limits: PackageLimits,
    key: &str,
) -> Result<Option<String>, String> {
    let packages = crate::packages::DirectoryPackages::in_state(state, limits)?.artifacts()?;
    let mut chosen: Option<kyubi_fs::PinnedText> = None;
    for (package, artifact) in packages {
        if !sources
            .connections
            .iter()
            .any(|c| c.enabled && c.digest == package.digest)
        {
            continue;
        }
        let pins = data_environment(&package, &artifact)?;
        let Some(encoded) = pins.get(std::ffi::OsStr::new(kyubi_fs::TEXT_PINS_ENV)) else {
            continue;
        };
        let pins: BTreeMap<String, kyubi_fs::PinnedText> =
            serde_json::from_str(encoded.to_str().ok_or("Invalid runtime document pins")?)
                .map_err(|_| "Invalid runtime document pins")?;
        if let Some(pin) = pins.get(key) {
            if chosen.as_ref().is_some_and(|old| old.sha256 != pin.sha256) {
                return Err(format!(
                    "Active packages disagree on runtime document {key}; select one consistent layout"
                ));
            }
            chosen = Some(pin.clone());
        }
    }
    chosen
        .map(|p| p.read().map_err(|e| format!("Runtime document {key}: {e}")))
        .transpose()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_package_path_that_leaves_the_package_is_refused_not_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let artifact = dir.path().join("fixture");
        std::fs::write(&artifact, b"x").unwrap();
        let mut package: InstalledAdapter = serde_json::from_value(serde_json::json!({
            "digest":"11".repeat(32), "bytes":1, "manifest": {
                "format_version":1,"id":"fixture","version":"1","publisher":"fixture",
                "contract":"source-v3","protocols":["fixture"],"platforms":["portable"],
                "resources":"signals","capabilities":["read"],
                "setup":{"id":"fixture","label":"Fixture","description":"Paths","fields":[],"actions":[]},
                "entry":{"kind":"native","artifact":"./fixture","arguments":[]},
                "files":[{"path":"./fixture","sha256":"22".repeat(32),"bytes":1}]
            }
        })).unwrap();
        let chunk = NonZeroUsize::new(64).unwrap();
        let pins = checked_files(&package, &artifact, None, chunk, chunk).unwrap();
        assert_eq!(pins.len(), 1, "a `./` is the same name");
        for outside in ["../outside", "/etc/passwd", "a/../../b"] {
            package.manifest.files[0].path = outside.into();
            assert!(
                checked_files(&package, &artifact, None, chunk, chunk).is_err(),
                "{outside}"
            );
        }
    }
    #[test]
    fn shipped_and_site_source_hosting_load() {
        assert_eq!(source_host(None).unwrap().kept_output_bytes.get(), 4096);
        assert_eq!(
            source_host(Some("kept_output_bytes = 64\n"))
                .unwrap()
                .kept_output_bytes
                .get(),
            64
        );
        assert!(source_host(Some("kept_output_bytes = 0\n")).is_err());
        assert!(source_host(Some("other = 1\n")).is_err());
    }

    #[test]
    fn package_environment_uses_explicit_private_storage_without_ambient_variables() {
        let dir = tempfile::tempdir().unwrap();
        let temporary = dir.path().join("package-temporary");
        let environment = environment(&temporary).unwrap();
        assert_eq!(environment.len(), 3);
        for key in ["TMPDIR", "TMP", "TEMP"] {
            assert_eq!(
                environment.get(std::ffi::OsStr::new(key)),
                Some(&temporary.canonicalize().unwrap().as_os_str().to_owned())
            );
        }
        assert!(temporary.is_dir());
        assert!(super::environment(Path::new("relative")).is_err());
        let file = dir.path().join("file");
        std::fs::write(&file, b"not a temporary directory").unwrap();
        assert!(super::environment(&file).is_err());
    }

    #[test]
    fn native_package_invocation_uses_its_declared_arguments_and_captured_budgets() {
        let mut package: InstalledAdapter = serde_json::from_value(serde_json::json!({
            "digest":"11".repeat(32), "bytes":1, "manifest": {
                "format_version":1,"id":"fixture","version":"1","publisher":"fixture",
                "contract":"source-v3","protocols":["fixture"],
                "platforms":[format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)],
                "resources":"signals","capabilities":["read"],
                "setup":{"id":"fixture","label":"Fixture","description":"Inert invocation test","fields":[],"actions":[]},
                "entry":{"kind":"native","artifact":"fixture","arguments":["--input","{request_bytes}","--output","{response_bytes}","--depth","{json_depth}","argument with spaces"]},
                "files":[{"path":"fixture","sha256":"22".repeat(32),"bytes":1}]
            }
        })).unwrap();
        let policy: SourcePolicy = crate::input::parse_toml(DEFAULTS).unwrap();
        let root = tempfile::tempdir().unwrap();
        let artifact = root.path().join("artifact with spaces");
        std::fs::write(&artifact, b"x").unwrap();
        let artifact = artifact.canonicalize().unwrap();
        let artifact = artifact.as_path();
        let (program, argv) = invocation(&package, artifact, None, &policy).unwrap();
        assert_eq!(program, artifact);
        assert_eq!(
            argv,
            vec![
                OsString::from("--input"),
                policy.request_bytes.to_string().into(),
                OsString::from("--output"),
                policy.response_bytes.to_string().into(),
                OsString::from("--depth"),
                policy.json_depth.to_string().into(),
                OsString::from("argument with spaces"),
            ]
        );
        let EntryPoint::Native { arguments, .. } = &mut package.manifest.entry else {
            unreachable!()
        };
        arguments.push("{unknown}".into());
        assert!(invocation(&package, artifact, None, &policy).is_err());
    }

    #[test]
    fn source_configuration_review_binds_exact_text_and_refuses_unsupported_requirements() {
        use kyubi_adapter_contract::{
            adapter_source::{WireChannel, WireProtocol},
            connection_setup::SetupDraft,
            installed_sources::SourceCandidate,
        };
        let mut package: InstalledAdapter = serde_json::from_value(serde_json::json!({
            "digest":"11".repeat(32), "bytes":1, "manifest": {
                "format_version":1,"id":"independent-source","version":"1.0.0","publisher":"fixture",
                "contract":"source-v3","protocols":["fixture"],"platforms":["portable"],"resources":"signals","capabilities":["read"],
                "setup":{"device_identity":[{"field":"endpoint","kind":"network_host"}],"id":"independent-source","label":"Fixture","description":"No device",
                    "fields":[{"id":"endpoint","label":"Endpoint","help":"Fixture","required":true,"max_bytes":128,"kind":{"type":"text"}}],"actions":[]},
                "entry":{"kind":"native","artifact":"source","arguments":[]},
                "files":[{"path":"source","sha256":"22".repeat(32),"bytes":1}]
            }
        })).unwrap();
        let mut candidate = SourceCandidate {
            version: 1,
            expected: "opening-head".into(),
            runtimes: vec![],
            connections: vec![InstalledConnection {
                resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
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
                    settings: Default::default(),
                    protocol: WireProtocol {
                        namespace: "fixture".into(),
                    },
                    address: "a".into(),
                    encoding: "u16be".into(),
                }],
                policy: crate::input::parse_toml(DEFAULTS).unwrap(),
            }],
        };
        let admission = crate::bootstrap_policy().unwrap().admission;
        let mut missing_identity = package.clone();
        missing_identity.manifest.setup.device_identity.clear();
        let desired = candidate.sources("unchanged settings".into());
        let cause = kyubi_integration::sources::validate(
            &desired,
            std::slice::from_ref(&missing_identity),
            admission,
        )
        .unwrap_err();
        assert!(cause.contains("Source source-a") && cause.contains("cannot be derived"));
        let mut overridden = desired.clone();
        overridden.connections[0].policy.device_address = Some("gateway-device-a".into());
        kyubi_integration::sources::validate(&overridden, &[missing_identity], admission).unwrap();
        assert_eq!(candidate.connections[0].policy.device_address, None);
        let encoded = toml::to_string(&candidate).unwrap();
        assert!(encoded.contains("[[source]]"));
        assert!(!encoded.contains("[[connections]]"));
        let decoded: SourceCandidate = crate::input::parse_toml(&encoded).unwrap();
        assert_eq!(decoded.connections, candidate.connections);
        assert!(
            crate::input::parse_toml::<SourceCandidate>(
                &encoded
                    .replace("[[source]]", "[[connections]]")
                    .replace("[source.", "[connections.")
            )
            .is_err(),
            "No legacy source-section aliases are admitted"
        );
        let review = |text: &str, current: &str, package: &InstalledAdapter| {
            kyubi_integration::sources::review(
                &candidate,
                text,
                current,
                std::slice::from_ref(package),
                admission,
                &|sources: &InstalledSources| sources.clone(),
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
        package.manifest.setup.actions.push(
            kyubi_adapter_contract::connection_setup::SetupAction {
                intent: None,
                id: "prepare".into(),
                label: "Prepare local identity".into(),
            },
        );
        assert!(review("exact candidate", "opening-head", &package).is_err());
        package
            .manifest
            .capabilities
            .push(kyubi_adapter_contract::adapter::ReadCapability::Setup);
        assert!(review("exact candidate", "opening-head", &package).is_ok());
        package.manifest.setup.fields[0].kind =
            kyubi_adapter_contract::connection_setup::SetupValueKind::Reference;
        assert!(review("exact candidate", "opening-head", &package).is_err());
        package.manifest.setup.fields[0].kind =
            kyubi_adapter_contract::connection_setup::SetupValueKind::Text;
        package.manifest.contract = "business-v1".into();
        assert!(review("exact candidate", "opening-head", &package).is_err());
        package.manifest.resources = kyubi_adapter_contract::adapter::ResourceKind::Business;
        package.manifest.setup.actions.clear();
        package.manifest.capabilities =
            vec![kyubi_adapter_contract::adapter::ReadCapability::BusinessPages];
        candidate.connections[0].resource = kyubi_adapter_contract::adapter::ResourceKind::Business;
        let check = |candidate: &SourceCandidate, package: &InstalledAdapter| {
            kyubi_integration::sources::review(
                candidate,
                "business candidate",
                "opening-head",
                std::slice::from_ref(package),
                admission,
                &|sources: &InstalledSources| sources.clone(),
            )
        };
        assert!(
            check(&candidate, &package).is_err(),
            "Business cannot select signal channels"
        );
        candidate.connections[0].channels.clear();
        assert!(
            check(&candidate, &package).is_ok(),
            "Business pages use the normal configuration review"
        );
        package.manifest.capabilities.clear();
        assert!(
            check(&candidate, &package).is_err(),
            "Business page capability is required"
        );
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
        let mut bad = policy.clone();
        bad.io_buffer_bytes = NonZeroUsize::new(bad.response_bytes.get() + 1).unwrap();
        assert!(bad.validate(admission).is_err());
        let mut bad = policy.clone();
        bad.recovery.max_values_per_chunk = NonZeroUsize::new(bad.values.get() - 1).unwrap();
        assert!(bad.validate(admission).is_err());
        let mut bad = policy;
        bad.recovery.emitted_key_capacity =
            NonZeroUsize::new(admission.max_capacity.get() + 1).unwrap();
        assert!(bad.validate(admission).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn runtime_can_select_ordinary_artifact_spelling_without_changing_default() {
        let policy: SourcePolicy = crate::input::parse_toml(DEFAULTS).unwrap();
        for (extended, ordinary) in [
            (
                r"\\?\C:\folder with spaces\source",
                r"C:\folder with spaces\source",
            ),
            (r"\\?\UNC\server\share\source", r"\\server\share\source"),
        ] {
            let argv = arguments(
                &["{artifact}".into(), "{artifact_absolute}".into()],
                Path::new(extended),
                &policy,
            )
            .unwrap();
            assert_eq!(argv, [OsString::from(extended), OsString::from(ordinary)]);
        }
    }

    #[test]
    fn executable_fingerprint_uses_own_budget_and_reports_oversize_by_name() {
        let policy = crate::bootstrap_policy().unwrap();
        let limit = policy.packages.executable_bytes;
        let fixture: toml::Table =
            toml::from_str(include_str!("../../../testdata/portability.toml")).unwrap();
        let size = fixture["executable_bytes"].as_integer().unwrap() as u64;
        assert!(size > policy.admission.max_capacity.get() as u64);
        assert!(size < limit.get() as u64);
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("large-reviewed-interpreter");
        let file = std::fs::File::create(&executable).unwrap();
        file.set_len(size).unwrap();
        let first = fingerprint(&executable, limit).unwrap();
        assert_eq!(first, fingerprint(&executable, limit).unwrap());
        let oversize = limit.get() as u64 + 1;
        file.set_len(oversize).unwrap();
        let cause = fingerprint(&executable, limit).unwrap_err();
        assert!(cause.contains("large-reviewed-interpreter"));
        assert!(cause.contains(&oversize.to_string()));
        assert!(cause.contains(&limit.to_string()));
        assert!(cause.contains("exceeds its byte budget"));
    }

    #[test]
    fn source_configuration_runtime_pin_and_explicit_argv_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("runtime");
        std::fs::write(&exe, b"reviewed executable").unwrap();
        let budget = crate::bootstrap_policy().unwrap().packages.executable_bytes;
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
            &sources.runtimes[0].arguments,
            Path::new("artifact with spaces"),
            &policy,
        )
        .unwrap();
        assert_eq!(argv[1], "artifact with spaces");
        assert_eq!(argv[2], OsString::from(policy.response_bytes.to_string()));
        sources.runtimes[0].arguments[1] = "{artifact_absolute}".into();
        verify_runtimes(&sources, budget).unwrap();
        sources.runtimes[0].arguments.push("{artifact}".into());
        assert!(verify_runtimes(&sources, budget).is_err());
        sources.runtimes[0].arguments.pop();
        sources.runtimes[0].arguments.push("{unknown}".into());
        assert!(
            arguments(
                &sources.runtimes[0].arguments,
                Path::new("artifact"),
                &policy
            )
            .is_err()
        );
        std::fs::write(&exe, b"replaced executable").unwrap();
        assert!(verify_runtimes(&sources, budget).is_err());
        std::fs::remove_file(&exe).unwrap();
        assert!(verify_runtimes(&sources, budget).is_err());
    }
}
