//! Test-support only. Installation uses the real repository and review binding.
use crate::packages::DirectoryPackages;
use kyubi_adapter_contract::adapter::{AdapterManifest, InstalledAdapter, PackageRepository};
use std::path::{Path, PathBuf};

/// Disposable installed artifact; the caller owns and removes its fixture root.
pub struct InstalledFixture {
    /// Exact reviewed installation.
    pub package: InstalledAdapter,
    /// Verified installed entry point.
    pub artifact: PathBuf,
    /// Repository used by normal package resolution.
    pub state: PathBuf,
}
/// Review/install through the same transaction used by the CLI, including upgrades.
pub fn install_candidate(state: &Path, candidate: &Path) -> Result<InstalledFixture, String> {
    let limits = crate::bootstrap_policy()
        .map_err(|error| error.to_string())?
        .packages;
    let mut repository = DirectoryPackages::in_state(state, limits)?;
    let source = candidate
        .to_str()
        .ok_or("Package fixture path is not UTF-8")?;
    let review = repository
        .review(source)
        .map_err(|error| error.to_string())?;
    let package = repository
        .install(source, &review.review)
        .map_err(|error| error.to_string())?;
    let artifact = repository
        .artifacts()?
        .into_iter()
        .find(|(p, _)| p.digest == package.digest)
        .ok_or("Installed fixture artifact missing")?
        .1;
    Ok(InstalledFixture {
        package,
        artifact,
        state: state.into(),
    })
}
/// Copy exact native bytes once, ask the package for metadata, then review/install.
pub fn install_native(
    root: &Path,
    executable: &Path,
    manifest: impl FnOnce(String, String, u64) -> Result<AdapterManifest, String>,
) -> Result<InstalledFixture, String> {
    let candidate = root.join("candidate");
    native_candidate(&candidate, executable, manifest)?;
    install_candidate(&root.join("state"), &candidate)
}
/// Prepare exact native bytes once; all fixtures use the same inventory path.
pub fn native_candidate(
    candidate: &Path,
    executable: &Path,
    manifest: impl FnOnce(String, String, u64) -> Result<AdapterManifest, String>,
) -> Result<(), String> {
    native_candidate_with_data(candidate, executable, manifest, &[])
}
/// Prepare reviewed runtime documents using the same native inventory transaction.
pub fn native_candidate_with_data(
    candidate: &Path,
    executable: &Path,
    manifest: impl FnOnce(String, String, u64) -> Result<AdapterManifest, String>,
    documents: &[(&str, &str)],
) -> Result<(), String> {
    std::fs::create_dir(candidate).map_err(|error| error.to_string())?;
    let name = executable
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Invalid fixture executable name")?;
    let bytes = std::fs::read(executable).map_err(|error| error.to_string())?;
    let mut manifest = manifest(name.into(), super::hash(&bytes), bytes.len() as u64)?;
    for (key, text) in documents {
        if !kyubi_adapter_contract::adapter::package_path(key) {
            return Err("Invalid fixture document path".into());
        }
        let path = candidate.join(key);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        kyubi_fs::save(&path, text.as_bytes()).map_err(|e| e.to_string())?;
        manifest.data.insert((*key).into(), (*key).into());
        manifest
            .files
            .push(kyubi_adapter_contract::adapter::PackageFile {
                path: (*key).into(),
                sha256: super::hash(text.as_bytes()),
                bytes: text.len() as u64,
            });
    }
    kyubi_fs::save(&candidate.join(name), &bytes).map_err(|error| error.to_string())?;
    kyubi_fs::save(
        &candidate.join(kyubi_adapter_contract::adapter::MANIFEST_FILE),
        toml::to_string(&manifest)
            .map_err(|error| error.to_string())?
            .as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}
/// Exercise the actual repository's upgrade admission, not a duplicate validator.
pub fn rejects_dropped_shape(fixture: &InstalledFixture) -> Result<(), String> {
    let mut manifest = fixture.package.manifest.clone();
    if manifest.compatibility.serves.pop().is_none() {
        return Ok(());
    }
    manifest.version.push_str("-qualification");
    let candidate = fixture
        .state
        .parent()
        .ok_or("Missing fixture parent")?
        .join("dropped-shape");
    native_candidate(&candidate, &fixture.artifact, |_, _, _| Ok(manifest))?;
    // The upgrade candidate carries the installed package's reviewed documents too;
    // without them admission stops at a missing file before it reaches the shape check.
    let mut installed = fixture.artifact.clone();
    for _ in Path::new(fixture.package.manifest.entry.artifact()).components() {
        installed.pop();
    }
    for file in &fixture.package.manifest.files {
        let target = candidate.join(&file.path);
        if !target.exists() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::copy(installed.join(&file.path), &target)
                .map_err(|error| error.to_string())?;
        }
    }
    match install_candidate(&fixture.state, &candidate) {
        Err(cause) if cause.contains("drops served") => Ok(()),
        Err(cause) => Err(format!("Wrong dropped-shape refusal: {cause}")),
        Ok(_) => Err("A package upgrade dropped a previously served shape".into()),
    }
}
