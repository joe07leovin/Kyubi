//! Explicitly reviewed local packages. Installation never executes package code.
use kyubi_adapter_contract::adapter::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

const REGISTRY: &str = "installed.toml";
const OBJECTS: &str = "objects";
/// Stable namespace inside operator-selected workspace state, not a deployment path.
pub const DIRECTORY: &str = "adapter-packages";
/// Distribution layout, relative to the installed collector executable.
/// Contents name exact bundled packages; this is not a built-in adapter list.
pub const DISTRIBUTION_CATALOG: &str = "adapters/catalog.toml";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DistributionCatalog {
    version: u32,
    packages: Vec<BundledPackage>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BundledPackage {
    directory: String,
    /// The package's own id (its manifest's), the one name installers and `--set` use; checked
    /// against the manifest. Catalogues made before 0.3.1 do not carry it.
    #[serde(default)]
    id: Option<String>,
    digest: String,
}

/// A bundled package whose installed bytes differ: the installed packages of its id before,
/// and the bundled package.
pub type Replaced = (Vec<InstalledAdapter>, InstalledAdapter);

/// One package of the bundled catalogue, admitted against its pin.
pub struct Bundled {
    /// The package folder beside the program.
    pub folder: PathBuf,
    /// Its reviewed manifest and digest.
    pub package: InstalledAdapter,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    packages: Vec<InstalledAdapter>,
    /// Pins a bundled replacement serves: an installed version's old digest and the digest of
    /// the bundled bytes that replaced it ([`DirectoryPackages::replace_bundled_each`]). A
    /// connection pinned to the old digest runs the replacing package, so an upgrade needs no
    /// collection change (which an install cannot make on a site that encrypts its logs).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    replaced: std::collections::BTreeMap<String, String>,
}

impl Registry {
    /// Every pin this registry serves: each installed package, and each pin a bundled
    /// replacement serves (the replacing package under the pinned digest), with the digest of
    /// the object that holds its bytes.
    fn served(&self) -> Vec<(InstalledAdapter, String)> {
        let mut out: Vec<_> = self
            .packages
            .iter()
            .map(|p| (p.clone(), p.digest.clone()))
            .collect();
        for (old, new) in &self.replaced {
            if let Some(package) = self.packages.iter().find(|p| &p.digest == new)
                && !self.packages.iter().any(|p| &p.digest == old)
            {
                let mut pinned = package.clone();
                pinned.digest = old.clone();
                out.push((pinned, new.clone()));
            }
        }
        out
    }
}

/// Whether this box may install a package: the one place the installation key will decide.
/// In 0.3 every bundled package is free ([`AllFree`]).
pub trait Entitlement {
    /// `Ok` when `package` (a manifest id) may be installed, else why not.
    ///
    /// # Errors
    /// The package is not covered by this box's entitlement.
    fn allows(&self, package: &str) -> Result<(), String>;
}

/// Every bundled package is free (release 0.3; no installation key yet).
pub struct AllFree;

impl Entitlement for AllFree {
    fn allows(&self, _package: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Filesystem implementation of the package port. Budgets are captured by its owner.
pub struct DirectoryPackages {
    root: PathBuf,
    limits: PackageLimits,
    /// The bundled package id being replaced by [`Self::replace_bundled_each`]: only then may
    /// its registered version give way to other bytes of the same version.
    replacing: Option<String>,
    /// The clock a file's last change is measured against before its verification is kept
    /// ([`kyubi_fs::Unchanged::take`]); the system clock unless [`Self::clocked`].
    clock: fn() -> std::time::SystemTime,
}

/// One installed package as this process verified it: the hash of its manifest bytes, for
/// every file the verification read the evidence (taken before reading) that it is unchanged,
/// and the result.
struct Verified {
    manifest: String,
    files: Vec<(PathBuf, kyubi_fs::Unchanged)>,
    package: InstalledAdapter,
}
/// Installed packages already verified by this process, by object folder. An installed
/// package is immutable (its folder is named by its manifest digest), so a start verifies each
/// one once and every later read in the same process (names, projections, source resolution,
/// each package launch) reuses that, as long as every file of it is provably unchanged. Bounded by the
/// registry's version budget: entries not in the registry just read are dropped.
static VERIFIED: Mutex<BTreeMap<PathBuf, Verified>> = Mutex::new(BTreeMap::new());

fn hash(bytes: &[u8]) -> String {
    kyubi_fs::hex::encode(&Sha256::digest(bytes))
}
fn io<T>(result: std::io::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("Package storage operation failed ({:?}, OS {:?}); inspect storage access and pending imports", error.kind(), error.raw_os_error()))
}

fn directory(path: &Path) -> Result<(), String> {
    let metadata = io(fs::symlink_metadata(path))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Managed package directory must be a directory without links".into());
    }
    Ok(())
}

fn ensure_directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => directory(path)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            io(kyubi_fs::create_dir_durable(path))?;
            directory(path)?;
        }
        Err(error) => return io(Err(error)),
    }
    io(kyubi_fs::private_directory(path))
}

impl DirectoryPackages {
    /// Install the exact default packages shipped with the trusted collector
    /// distribution. This is explicit caller authority, never source input or a
    /// remotely fetched catalogue. No package is executed or connection granted.
    pub fn install_bundled(&mut self, catalog: &Path) -> Result<Vec<InstalledAdapter>, String> {
        let candidates = self.bundled(catalog)?;
        self.install_admitted(candidates)
    }

    /// Install only the bundled packages whose manifest id is in `chosen`, through the same
    /// pins, review and registry as [`Self::install_bundled`]. An id the catalogue does not
    /// carry is refused before anything is installed.
    pub fn install_bundled_chosen(
        &mut self,
        catalog: &Path,
        chosen: &std::collections::BTreeSet<String>,
    ) -> Result<Vec<InstalledAdapter>, String> {
        let candidates: Vec<_> = self
            .bundled(catalog)?
            .into_iter()
            .filter(|b| chosen.contains(&b.package.manifest.id))
            .collect();
        let offered: std::collections::BTreeSet<_> = candidates
            .iter()
            .map(|b| b.package.manifest.id.clone())
            .collect();
        if offered.len() != chosen.len() {
            return Err("A chosen package is not in the bundled catalogue".into());
        }
        self.install_admitted(candidates)
    }

    /// Install the bundled packages named in `chosen`, one at a time and in that order, through
    /// the same pins, review and registry as [`Self::install_bundled`]: the catalogue is admitted
    /// once, then each package gets its own result in `each`, so one that fails does not stop the
    /// others.
    ///
    /// # Errors
    /// The catalogue cannot be admitted; nothing is installed then.
    pub fn install_bundled_each(
        &mut self,
        catalog: &Path,
        chosen: &[String],
        each: &mut dyn FnMut(&str, Result<InstalledAdapter, String>),
    ) -> Result<(), String> {
        let mut admitted: std::collections::BTreeMap<String, Bundled> = self
            .bundled(catalog)?
            .into_iter()
            .map(|b| (b.package.manifest.id.clone(), b))
            .collect();
        for id in chosen {
            let result = match admitted.remove(id) {
                None => Err("not in the bundled catalogue".to_owned()),
                Some(bundled) => self
                    .install_admitted(vec![bundled])
                    .and_then(|mut done| done.pop().ok_or_else(|| "nothing installed".to_owned())),
            };
            each(id, result);
        }
        Ok(())
    }

    /// The bundled packages installed here whose bytes are not the bundled ones, by id: the
    /// installed packages of it (none of them the bundled digest) and the bundled package.
    fn stale(
        &self,
        catalog: &Path,
    ) -> Result<std::collections::BTreeMap<String, (Vec<InstalledAdapter>, Bundled)>, String> {
        let (registry, _) = self.registry()?;
        Ok(self
            .bundled(catalog)?
            .into_iter()
            .filter_map(|b| {
                let installed: Vec<_> = registry
                    .packages
                    .iter()
                    .filter(|p| p.manifest.id == b.package.manifest.id)
                    .cloned()
                    .collect();
                (!installed.is_empty() && installed.iter().all(|p| p.digest != b.package.digest))
                    .then(|| (b.package.manifest.id.clone(), (installed, b)))
            })
            .collect())
    }

    /// The bundled packages installed here whose bytes are not the bundled ones: each with the
    /// installed packages of its id and the bundled package. An upgrade that replaced the
    /// program left them; `adapters bundled --set` replaces them.
    ///
    /// # Errors
    /// The catalogue cannot be admitted or the registry cannot be read.
    pub fn stale_bundled(&self, catalog: &Path) -> Result<Vec<Replaced>, String> {
        Ok(self
            .stale(catalog)?
            .into_values()
            .map(|(installed, bundled)| (installed, bundled.package))
            .collect())
    }

    /// Install the bundled bytes of each installed package in `ids` whose bytes differ from the
    /// bundled ones: a newer version is added beside the old one, other bytes of the same
    /// version replace it in the registry (the old object is kept). Each such id gets its result
    /// in `each`: the installed packages of it before, and the bundled one now installed. An id
    /// whose bundled bytes are installed already is left as it is.
    ///
    /// # Errors
    /// The catalogue cannot be admitted; nothing is installed then.
    pub fn replace_bundled_each(
        &mut self,
        catalog: &Path,
        ids: &[String],
        each: &mut dyn FnMut(&str, Result<Replaced, String>),
    ) -> Result<(), String> {
        let mut stale = self.stale(catalog)?;
        for id in ids {
            let Some((old, bundled)) = stale.remove(id) else {
                continue;
            };
            self.replacing = Some(id.clone());
            let result = self
                .install_admitted(vec![bundled])
                .and_then(|mut done| done.pop().ok_or_else(|| "nothing installed".to_owned()))
                .map(|new| (old, new));
            self.replacing = None;
            each(id, result);
        }
        Ok(())
    }

    /// Unregister the installed package `id` (every version of it). Its stored object is kept,
    /// so installing it again reconciles the same bytes; nothing is executed or deleted.
    ///
    /// # Errors
    /// The registry cannot be read or written, or `id` is not installed.
    pub fn unregister(&mut self, id: &str) -> Result<(), String> {
        ensure_directory(&self.root)?;
        let registry_path = self.root.join(REGISTRY);
        let _lease = io(kyubi_fs::FileLease::acquire(&registry_path))?;
        let (mut registry, _) = self.registry()?;
        let before = registry.packages.len();
        registry.packages.retain(|p| p.manifest.id != id);
        let kept: Vec<String> = registry.packages.iter().map(|p| p.digest.clone()).collect();
        registry.replaced.retain(|_, to| kept.contains(to));
        if registry.packages.len() == before {
            return Err(format!("{id} is not installed"));
        }
        let encoded = toml::to_string(&registry).map_err(|_| "Cannot encode package registry")?;
        kyubi_fs::save_private(&registry_path, encoded.as_bytes())
            .map_err(|e| format!("Cannot write package registry: {e}"))
    }

    /// The whole bundled catalogue admitted (every pin matches its package) before anything is
    /// offered or installed: each package's folder and its reviewed manifest.
    pub fn bundled(&self, catalog: &Path) -> Result<Vec<Bundled>, String> {
        let bytes = io(crate::input::read_bounded(
            catalog,
            self.limits.document_bytes,
        ))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| "Bundled catalogue must be UTF-8")?;
        let catalog_data: DistributionCatalog =
            crate::input::parse_toml(text).map_err(|_| "Invalid bundled package catalogue")?;
        if catalog_data.version != 1 || catalog_data.packages.len() > self.limits.versions.get() {
            return Err("Unsupported or oversized bundled package catalogue".into());
        }
        let root = catalog
            .parent()
            .ok_or("Missing bundled catalogue directory")?;
        directory(root)?;
        let mut directories = std::collections::BTreeSet::new();
        let mut candidates = Vec::new();
        for bundled in catalog_data.packages {
            if !package_path(&bundled.directory)
                || !directories.insert(bundled.directory.to_ascii_lowercase())
                || bundled.digest.parse::<kyubi_core::Hash32>().is_err()
                || bundled.digest != bundled.digest.to_ascii_lowercase()
            {
                return Err("Invalid or repeated bundled package pin".into());
            }
            let path = root.join(bundled.directory);
            let source = path
                .to_str()
                .ok_or("Bundled package path must be UTF-8")?
                .to_owned();
            // Admitted by its pin: the package as it is on disk. Installing it reviews it
            // against the registry (an installed version with other bytes is no reason to
            // refuse the catalogue: it is what an upgrade replaces).
            let package = self.capture(Path::new(&source))?;
            if package.digest != bundled.digest {
                return Err("Bundled package differs from its distribution pin".into());
            }
            if bundled
                .id
                .as_ref()
                .is_some_and(|id| *id != package.manifest.id)
            {
                return Err("Bundled package id differs from its manifest's".into());
            }
            candidates.push(Bundled {
                folder: path,
                package,
            });
        }
        Ok(candidates)
    }

    fn install_admitted(
        &mut self,
        candidates: Vec<Bundled>,
    ) -> Result<Vec<InstalledAdapter>, String> {
        let mut installed = Vec::new();
        for bundled in candidates {
            let source = bundled
                .folder
                .to_str()
                .ok_or("Bundled package path must be UTF-8")?
                .to_owned();
            // Earlier default installs advance the same registry, so capture
            // its current revision while retaining the admitted immutable pin.
            let review = self.review(&source).map_err(|error| error.to_string())?;
            if review.package.digest != bundled.package.digest {
                return Err("Bundled package changed during installation".into());
            }
            installed.push(
                self.install(&source, &review.review)
                    .map_err(|error| error.to_string())?,
            );
        }
        Ok(installed)
    }

    /// Capture managed package storage relative to the existing workspace authority.
    pub fn in_state(state: &Path, limits: PackageLimits) -> Result<Self, String> {
        Self::new(
            std::path::absolute(state)
                .map_err(|_| "Cannot resolve package state")?
                .join(DIRECTORY),
            limits,
        )
    }

    /// The folder the installed packages are kept in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The packages a person installed, each once: the list to choose from and to show. The pins
    /// a bundled replacement still serves to connections ([`Self::artifacts`]) are not packages
    /// of their own and are not listed, or every upgrade would show the same package again.
    ///
    /// # Errors
    /// The registry cannot be read.
    pub fn chosen(&self) -> Result<Vec<InstalledAdapter>, String> {
        self.registry().map(|(registry, _)| registry.packages)
    }

    /// Verify one bounded registry snapshot, returning immutable artifact locations.
    pub fn artifacts(&self) -> Result<Vec<(InstalledAdapter, PathBuf)>, String> {
        let (registry, _) = self.registry()?;
        registry
            .served()
            .into_iter()
            .map(|(package, object)| {
                let path = self.regular(
                    &self.root.join(OBJECTS).join(&object),
                    package.manifest.entry.artifact(),
                )?;
                Ok((package, path))
            })
            .collect()
    }
    /// Open managed storage at an absolute operator-selected location.
    pub fn new(root: PathBuf, limits: PackageLimits) -> Result<Self, String> {
        if !root.is_absolute() {
            return Err("Package storage must be absolute".into());
        }
        Ok(Self {
            root,
            limits,
            replacing: None,
            clock: std::time::SystemTime::now,
        })
    }

    /// The same storage measuring a file's age with `clock` (a test shows installed files as
    /// long settled without waiting for them).
    #[must_use]
    pub fn clocked(self, clock: fn() -> std::time::SystemTime) -> Self {
        Self { clock, ..self }
    }

    fn registry(&self) -> Result<(Registry, String), String> {
        match fs::symlink_metadata(&self.root) {
            Ok(_) => directory(&self.root)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Registry::default(), "absent".into()));
            }
            Err(error) => return io(Err(error)),
        }
        let path = self.root.join(REGISTRY);
        let raw = match crate::input::read_bounded(&path, self.limits.document_bytes) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Registry::default(), "absent".into()));
            }
            Err(_) => return Err("Cannot read package registry".into()),
        };
        let text = std::str::from_utf8(&raw).map_err(|_| "Invalid package registry encoding")?;
        let registry: Registry = crate::input::parse_toml(text).map_err(|e| e.to_string())?;
        if registry.packages.len() > self.limits.versions.get() {
            return Err("Package registry exceeds the configured version budget".into());
        }
        let mut identities = std::collections::BTreeSet::new();
        for package in &registry.packages {
            directory(&self.root.join(OBJECTS))?;
            package
                .manifest
                .validate(self.limits)
                .map_err(|error| error.to_string())?;
            if !identities.insert((&package.manifest.id, &package.manifest.version))
                || package.digest.parse::<kyubi_core::Hash32>().is_err()
                || package.digest != package.digest.to_ascii_lowercase()
            {
                return Err("Invalid or repeated package registration".into());
            }
            let actual = self.verified(&self.root.join(OBJECTS).join(&package.digest))?;
            if actual.digest != package.digest
                || actual.bytes != package.bytes
                || toml::to_string(&actual.manifest).ok() != toml::to_string(&package.manifest).ok()
            {
                return Err("Installed package integrity check failed".into());
            }
        }
        let kept = registry
            .packages
            .iter()
            .map(|package| self.root.join(OBJECTS).join(&package.digest))
            .collect::<std::collections::BTreeSet<_>>();
        VERIFIED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|folder, _| !folder.starts_with(&self.root) || kept.contains(folder));
        Ok((registry, hash(&raw)))
    }

    /// Verify one installed package folder, or reuse this process's earlier verification of
    /// it when its manifest bytes are the same and all its files are provably unchanged.
    fn verified(&self, source: &Path) -> Result<InstalledAdapter, String> {
        let manifest_path = self.regular(source, MANIFEST_FILE)?;
        let raw = io(crate::input::read_bounded(
            &manifest_path,
            self.limits.document_bytes,
        ))?;
        let text = std::str::from_utf8(&raw).map_err(|_| "Invalid manifest encoding")?;
        let manifest: AdapterManifest =
            crate::input::parse_toml(text).map_err(|e| e.to_string())?;
        let mut paths = vec![manifest_path];
        for path in manifest.data.values() {
            paths.push(self.regular(source, path)?);
        }
        for file in &manifest.files {
            paths.push(self.regular(source, &file.path)?);
        }
        let manifest = hash(&raw);
        if let Some(earlier) = VERIFIED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(source)
            && earlier.manifest == manifest
            && earlier.files.len() == paths.len()
            && earlier
                .files
                .iter()
                .zip(&paths)
                .all(|((held, unchanged), path)| held == path && unchanged.holds(path))
        {
            return Ok(earlier.package.clone());
        }
        // Evidence is taken before the files are read, so what is verified is what it covers.
        // Where any file has none (none on this platform, or changed within a tick of now),
        // nothing is kept and the next read verifies again.
        let now = (self.clock)();
        let files = paths
            .into_iter()
            .map(|path| {
                kyubi_fs::Unchanged::take(&path, now)
                    .ok()
                    .flatten()
                    .map(|unchanged| (path, unchanged))
            })
            .collect::<Option<Vec<_>>>();
        let package = self.capture(source)?;
        if let Some(files) = files {
            VERIFIED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(
                    source.to_path_buf(),
                    Verified {
                        manifest,
                        files,
                        package: package.clone(),
                    },
                );
        }
        Ok(package)
    }

    fn regular(&self, root: &Path, relative: &str) -> Result<PathBuf, String> {
        if !package_path(relative) {
            return Err("Invalid package path".into());
        }
        let mut path = root.to_path_buf();
        if !io(fs::symlink_metadata(root))?.is_dir()
            || io(fs::symlink_metadata(root))?.file_type().is_symlink()
        {
            return Err("Package directory must not be a link".into());
        }
        for part in relative.split('/') {
            path.push(part);
            if io(fs::symlink_metadata(&path))?.file_type().is_symlink() {
                return Err("Package links are not supported".into());
            }
        }
        if !io(fs::symlink_metadata(&path))?.is_file() {
            return Err("Package artifact must be a regular file".into());
        }
        Ok(path)
    }

    fn artifact(
        &self,
        path: &Path,
        expected: &PackageFile,
        mut output: Option<&mut File>,
    ) -> Result<(), String> {
        #[cfg(test)]
        tests::HASHED.with(|n| n.set(n.get() + 1));
        let mut input = io(File::open(path))?;
        let mut buffer = vec![0; self.limits.copy_chunk_bytes.get()];
        let mut digest = Sha256::new();
        let mut bytes = 0_u64;
        loop {
            let count = io(input.read(&mut buffer))?;
            if count == 0 {
                break;
            }
            bytes = bytes
                .checked_add(count as u64)
                .ok_or("Package length overflow")?;
            if bytes > expected.bytes {
                return Err("Package artifact length changed".into());
            }
            digest.update(&buffer[..count]);
            if let Some(file) = output.as_mut() {
                io(file.write_all(&buffer[..count]))?;
            }
        }
        let actual: String = kyubi_fs::hex::encode(&digest.finalize());
        if bytes != expected.bytes || actual != expected.sha256 {
            return Err(
                "Package artifact hash or length differs from the reviewed inventory".into(),
            );
        }
        Ok(())
    }

    fn capture(&self, source: &Path) -> Result<InstalledAdapter, String> {
        let manifest_path = self.regular(source, MANIFEST_FILE)?;
        let raw = io(crate::input::read_bounded(
            &manifest_path,
            self.limits.document_bytes,
        ))?;
        let text = std::str::from_utf8(&raw).map_err(|_| "Invalid manifest encoding")?;
        let manifest: AdapterManifest =
            crate::input::parse_toml(text).map_err(|e| e.to_string())?;
        manifest
            .validate(self.limits)
            .map_err(|error| error.to_string())?;
        for (key, path) in &manifest.data {
            let path = self.regular(source, path)?;
            let bytes =
                crate::input::read_bounded(&path, self.limits.document_bytes).map_err(|_| {
                    format!("Runtime document {key} exceeds document admission or cannot be read")
                })?;
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| format!("Runtime document {key} is not UTF-8"))?;
            match path.extension().and_then(|s| s.to_str()) {
                Some("toml") => {
                    toml::from_str::<toml::Value>(text).map_err(|e| {
                        format!(
                            "Runtime document {key}: invalid TOML syntax at bytes {:?}",
                            e.span()
                        )
                    })?;
                }
                Some("json") => {
                    serde_json::from_str::<serde_json::Value>(text).map_err(|e| {
                        format!(
                            "Runtime document {key}: invalid JSON syntax at line {}, column {}",
                            e.line(),
                            e.column()
                        )
                    })?;
                }
                _ => {}
            }
        }

        let mut bytes = raw.len() as u64;
        for file in &manifest.files {
            bytes = bytes
                .checked_add(file.bytes)
                .ok_or("Package length overflow")?;
            if bytes > self.limits.package_bytes.get() as u64 {
                return Err("Package byte budget exceeded".into());
            }
            self.artifact(&self.regular(source, &file.path)?, file, None)?;
        }
        Ok(InstalledAdapter {
            manifest,
            digest: hash(&raw),
            bytes,
        })
    }

    fn proposed(&self, source: &str) -> Result<(Registry, PackageReview), String> {
        let path = Path::new(source);
        if !path.is_absolute() {
            return Err("Choose an absolute package directory".into());
        }
        let (registry, expected) = self.registry()?;
        let package = self.capture(path)?;
        if !registry
            .packages
            .iter()
            .any(|item| item.digest == package.digest)
        {
            for previous in registry
                .packages
                .iter()
                .filter(|item| item.manifest.id == package.manifest.id)
            {
                package
                    .manifest
                    .compatibility
                    .preserves(&previous.manifest.compatibility)
                    .map_err(|error| error.to_string())?;
            }
        }
        if self.replacing.as_deref() != Some(package.manifest.id.as_str())
            && registry.packages.iter().any(|p| {
                p.manifest.id == package.manifest.id
                    && p.manifest.version == package.manifest.version
                    && p.digest != package.digest
            })
        {
            return Err(
                "This adapter version is already registered with different contents".into(),
            );
        }
        // Length-delimited fields prevent ambiguity; this is a review format domain.
        let review = hash(
            &serde_json::to_vec(&(
                "kyubi-package-review-v1",
                source,
                &expected,
                &package.digest,
            ))
            .map_err(|_| "Cannot encode package review")?,
        );
        Ok((
            registry,
            PackageReview {
                package,
                expected,
                review,
            },
        ))
    }

    fn retained_usage(&self, root: &Path) -> Result<(u64, usize), String> {
        let mut directories = vec![root.to_path_buf()];
        let mut entries = 0_usize;
        let mut bytes = 0_u64;
        while let Some(directory) = directories.pop() {
            for entry in io(fs::read_dir(directory))? {
                entries = entries
                    .checked_add(1)
                    .ok_or("Package entry count overflow")?;
                if entries > self.limits.scan_entries.get() {
                    return Err("Package storage entry budget exceeded".into());
                }
                let entry = io(entry)?;
                let metadata = io(fs::symlink_metadata(entry.path()))?;
                if metadata.file_type().is_symlink() {
                    return Err("Managed package storage contains a link".into());
                }
                if metadata.is_dir() {
                    directories.push(entry.path());
                } else if metadata.is_file() {
                    bytes = bytes
                        .checked_add(metadata.len())
                        .ok_or("Package storage size overflow")?;
                    if bytes > self.limits.installed_bytes.get() as u64 {
                        return Err("Package storage byte budget exceeded".into());
                    }
                } else {
                    return Err("Managed package storage contains a nonregular entry".into());
                }
            }
        }
        Ok((bytes, entries))
    }

    fn object_entries(&self, manifest: &AdapterManifest) -> Result<usize, String> {
        // The wrapper directory and manifest are filesystem entries too.
        let mut names = std::collections::BTreeSet::from([String::new(), MANIFEST_FILE.to_owned()]);
        for file in &manifest.files {
            let mut prefix = String::new();
            for part in file.path.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                names.insert(prefix.to_ascii_lowercase());
                if names.len() > self.limits.scan_entries.get() {
                    return Err("Package directory inventory exceeds the entry budget".into());
                }
            }
        }
        Ok(names.len())
    }
}

impl PackageRepository for DirectoryPackages {
    fn installed(
        &self,
    ) -> Result<Vec<InstalledAdapter>, kyubi_adapter_contract::adapter::PackageRepositoryError>
    {
        self.registry()
            .map(|r| r.0.served().into_iter().map(|(p, _)| p).collect())
            .map_err(Into::into)
    }
    fn review(
        &self,
        source: &str,
    ) -> Result<PackageReview, kyubi_adapter_contract::adapter::PackageRepositoryError> {
        self.proposed(source).map(|r| r.1).map_err(Into::into)
    }
    fn install(
        &mut self,
        source: &str,
        review: &str,
    ) -> Result<InstalledAdapter, kyubi_adapter_contract::adapter::PackageRepositoryError> {
        ensure_directory(&self.root)?;
        let registry_path = self.root.join(REGISTRY);
        let _lease = io(kyubi_fs::FileLease::acquire(&registry_path))?;
        let (mut registry, proposal) = self.proposed(source)?;
        if proposal.review != review {
            return Err("Package or registry changed; review again".into());
        }
        if registry
            .packages
            .iter()
            .any(|p| p.digest == proposal.package.digest)
        {
            return Ok(proposal.package);
        }
        if registry.packages.len() >= self.limits.versions.get() {
            return Err("Installed version budget reached".into());
        }
        let objects = self.root.join(OBJECTS);
        ensure_directory(&objects)?;
        let destination = objects.join(&proposal.package.digest);
        // Existing orphan content is never overwritten. Exact verified objects may be reconciled.
        if !destination.try_exists().map_err(|source| {
            kyubi_adapter_contract::adapter::PackageRepositoryError::Failed {
                message: "Cannot inspect package destination".into(),
                source: Box::new(source),
            }
        })? {
            let (retained, entries) = self.retained_usage(&objects)?;
            let added = self.object_entries(&proposal.package.manifest)?;
            if entries
                .checked_add(added)
                .is_none_or(|sum| sum > self.limits.scan_entries.get())
            {
                return Err("Package storage entry budget reached".into());
            }
            if retained
                .checked_add(proposal.package.bytes)
                .is_none_or(|sum| sum > self.limits.installed_bytes.get() as u64)
            {
                return Err(
                    "Package storage byte budget reached; existing objects are preserved".into(),
                );
            }
            let stage = objects.join(format!("{}.pending", proposal.package.digest));
            io(fs::create_dir(&stage))?;
            io(kyubi_fs::private_directory(&stage))?;
            let raw = io(crate::input::read_bounded(
                &self.regular(Path::new(source), MANIFEST_FILE)?,
                self.limits.document_bytes,
            ))?;
            if hash(&raw) != proposal.package.digest {
                return Err("Manifest changed; review again".into());
            }
            let mut manifest = io(OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(stage.join(MANIFEST_FILE)))?;
            io(kyubi_fs::owner_only(&stage.join(MANIFEST_FILE)))?;
            io(manifest.write_all(&raw))?;
            io(manifest.sync_all())?;
            drop(manifest);
            for artifact in &proposal.package.manifest.files {
                let output_path = stage.join(&artifact.path);
                if let Some(parent) = output_path.parent() {
                    io(kyubi_fs::create_dir_durable(parent))?;
                    io(kyubi_fs::private_directory(parent))?;
                }
                let mut output = io(OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&output_path))?;
                io(kyubi_fs::owner_only(&output_path))?;
                self.artifact(
                    &self.regular(Path::new(source), &artifact.path)?,
                    artifact,
                    Some(&mut output),
                )?;
                if matches!(&proposal.package.manifest.entry, EntryPoint::Native { artifact: entry, .. } if entry == &artifact.path)
                {
                    io(kyubi_fs::executable_owner_only(&output_path))?;
                }
                io(output.sync_all())?;
            }
            self.capture(&stage)?;
            io(kyubi_fs::sync_dir(&stage))?;
            io(kyubi_fs::rename(&stage, &destination))?;
            io(kyubi_fs::sync_dir(&objects))?;
        }
        let actual = self.capture(&destination)?;
        if actual.digest != proposal.package.digest {
            return Err("Installed object integrity mismatch".into());
        }
        // A bundled replacement: the same version's other bytes leave the registry (their
        // object is kept, as an unregistered package's is).
        // Connections pinned to the old bytes are served the new ones (`replaced`).
        if self.replacing.as_deref() == Some(actual.manifest.id.as_str()) {
            let old: Vec<String> = registry
                .packages
                .iter()
                .filter(|p| {
                    p.manifest.id == actual.manifest.id
                        && p.manifest.version == actual.manifest.version
                        && p.digest != actual.digest
                })
                .map(|p| p.digest.clone())
                .collect();
            registry.packages.retain(|p| !old.contains(&p.digest));
            for to in registry.replaced.values_mut() {
                if old.contains(to) {
                    to.clone_from(&actual.digest);
                }
            }
            for digest in old {
                registry.replaced.insert(digest, actual.digest.clone());
            }
            registry.replaced.remove(&actual.digest);
        }
        registry.packages.push(actual.clone());
        if self.registry()?.1 != proposal.expected {
            return Err("Package registry changed during installation; review again".into());
        }
        let encoded = toml::to_string(&registry).map_err(|source| {
            kyubi_adapter_contract::adapter::PackageRepositoryError::Failed {
                message: "Cannot encode package registry".into(),
                source: Box::new(source),
            }
        })?;
        if encoded.len() > self.limits.document_bytes.get() {
            return Err("Package registry document budget reached".into());
        }
        let pending = self.root.join("installed.toml.pending");
        let mut output = io(OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending))?;
        io(kyubi_fs::owner_only(&pending))?;
        io(output.write_all(encoded.as_bytes()))?;
        io(output.sync_all())?;
        drop(output);
        io(kyubi_fs::rename(&pending, &registry_path))?;
        io(kyubi_fs::sync_dir(&self.root))?;
        Ok(actual)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_adapter_contract::connection_setup::SetupAdapter;
    use std::num::NonZeroUsize;

    fn limits() -> PackageLimits {
        let nz = |n| NonZeroUsize::new(n).unwrap();
        PackageLimits {
            executable_bytes: crate::bootstrap_policy().unwrap().packages.executable_bytes,
            document_bytes: nz(65536),
            package_bytes: nz(131072),
            files: nz(8),
            installed_bytes: nz(524288),
            versions: nz(4),
            copy_chunk_bytes: nz(7),
            scan_entries: nz(64),
        }
    }
    fn candidate(root: &Path, id: &str) -> PathBuf {
        let path = root.join(id);
        fs::create_dir(&path).unwrap();
        let artifact = b"disposable bridge bytes, deliberately never executed";
        fs::write(path.join("bridge.jar"), artifact).unwrap();
        let manifest = AdapterManifest {
            position_bytes: None,
            sections: Default::default(),
            data: Default::default(),
            implementation_version: None,
            compatibility: Default::default(),
            outage_heartbeat_ms: None,
            performance: Some(
                serde_json::from_str(include_str!("../../../testdata/source-rating.json")).unwrap(),
            ),
            channel_setup: None,
            credentials: vec![],
            format_version: PACKAGE_VERSION,
            id: id.into(),
            version: "1.0.0".into(),
            publisher: "fixture".into(),
            contract: "source-v3".into(),
            protocols: vec!["fixture".into()],
            platforms: vec!["portable".into()],
            resources: ResourceKind::Signals,
            sink: None,
            command: None,
            capabilities: vec![ReadCapability::Read],
            setup: SetupAdapter {
                device_identity: Vec::new(),
                id: id.into(),
                label: "Fixture".into(),
                description: "Not an executable adapter".into(),
                fields: vec![kyubi_adapter_contract::connection_setup::SetupField {
                    essential: None,
                    draft: None,
                    id: "endpoint".into(),
                    label: "Endpoint".into(),
                    help: "Fixture only".into(),
                    required: true,
                    max_bytes: NonZeroUsize::new(256).unwrap(),
                    kind: kyubi_adapter_contract::connection_setup::SetupValueKind::Text,
                    default: None,
                    apply: None,
                }],
                actions: vec![],
            },
            entry: EntryPoint::Runtime {
                runtime: "java".into(),
                artifact: "bridge.jar".into(),
                arguments: vec![],
            },
            files: vec![PackageFile {
                path: "bridge.jar".into(),
                sha256: hash(artifact),
                bytes: artifact.len() as u64,
            }],
        };
        fs::write(
            path.join(MANIFEST_FILE),
            toml::to_string(&manifest).unwrap(),
        )
        .unwrap();
        path
    }
    #[test]
    fn signal_package_admission_requires_its_own_valid_reference_rating() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "independent-rating");
        let path = source.join(MANIFEST_FILE);
        let original = fs::read_to_string(&path).unwrap();
        let mut manifest: AdapterManifest = toml::from_str(&original).unwrap();
        let repository = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        assert!(repository.review(source.to_str().unwrap()).is_ok());
        let rating = manifest.performance.take();
        fs::write(&path, toml::to_string(&manifest).unwrap()).unwrap();
        assert!(repository.review(source.to_str().unwrap()).is_err());
        manifest.performance = rating;
        manifest.performance.as_mut().unwrap().conditions.clear();
        fs::write(&path, toml::to_string(&manifest).unwrap()).unwrap();
        assert!(repository.review(source.to_str().unwrap()).is_err());
        fs::write(&path, original).unwrap();
        assert!(repository.review(source.to_str().unwrap()).is_ok());
    }

    #[test]
    fn an_upgrade_replaces_the_installed_bundled_bytes_of_the_same_version() {
        let dir = tempfile::tempdir().unwrap();
        let distribution = dir.path().join("distribution");
        fs::create_dir(&distribution).unwrap();
        let a = candidate(&distribution, "independent-a");
        let catalog = distribution.join("catalog.toml");
        let pin = |path: &Path| hash(&fs::read(path.join(MANIFEST_FILE)).unwrap());
        let write_catalog = |digest: String| {
            let data = DistributionCatalog {
                version: 1,
                packages: vec![BundledPackage {
                    directory: "independent-a".into(),
                    id: None,
                    digest,
                }],
            };
            fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        };
        write_catalog(pin(&a));
        let mut repository = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        let chosen: std::collections::BTreeSet<String> = ["independent-a".into()].into();
        let old = repository
            .install_bundled_chosen(&catalog, &chosen)
            .unwrap()
            .remove(0);
        assert!(repository.stale_bundled(&catalog).unwrap().is_empty());
        // A new program brings other bytes under the same id and version.
        let artifact = b"the new build's bridge bytes, never executed either";
        fs::write(a.join("bridge.jar"), artifact).unwrap();
        let mut manifest: AdapterManifest =
            toml::from_str(&fs::read_to_string(a.join(MANIFEST_FILE)).unwrap()).unwrap();
        manifest.files[0].sha256 = hash(artifact);
        manifest.files[0].bytes = artifact.len() as u64;
        fs::write(a.join(MANIFEST_FILE), toml::to_string(&manifest).unwrap()).unwrap();
        write_catalog(pin(&a));
        let stale = repository.stale_bundled(&catalog).unwrap();
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].0[0].digest, old.digest);
        // A plain install still refuses other bytes for a registered version.
        assert!(
            repository
                .install_bundled_chosen(&catalog, &chosen)
                .is_err()
        );
        let mut results = Vec::new();
        repository
            .replace_bundled_each(&catalog, &["independent-a".into()], &mut |id, r| {
                results.push((id.to_owned(), r));
            })
            .unwrap();
        let (_, replaced) = results.pop().unwrap();
        let (before, new) = replaced.unwrap();
        assert_eq!(before[0].digest, old.digest);
        assert_ne!(new.digest, old.digest);
        assert_eq!(new.manifest.version, old.manifest.version);
        // The registry keeps only the new bytes of that version; a connection still pinned to
        // the old digest is served them, so what runs is the new bytes either way.
        let (registry, _) = repository.registry().unwrap();
        assert_eq!(registry.packages.len(), 1);
        assert_eq!(registry.packages[0].digest, new.digest);
        let served = repository.artifacts().unwrap();
        assert_eq!(served.len(), 2);
        for digest in [&new.digest, &old.digest] {
            let (package, path) = served.iter().find(|(p, _)| &p.digest == digest).unwrap();
            assert_eq!(package.manifest.version, old.manifest.version);
            assert_eq!(fs::read(path).unwrap(), artifact);
        }
        assert!(
            repository
                .installed()
                .unwrap()
                .iter()
                .any(|p| p.digest == old.digest)
        );
        // A person sees and chooses the package once, however many upgrades replaced its bytes.
        let chosen = repository.chosen().unwrap();
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].digest, new.digest);
        assert_eq!(repository.installed().unwrap().len(), 2);
        assert!(repository.stale_bundled(&catalog).unwrap().is_empty());
        // Unregistered: no pin is served any more.
        repository.unregister("independent-a").unwrap();
        assert!(repository.artifacts().unwrap().is_empty());
    }

    #[test]
    fn only_the_chosen_bundled_packages_are_installed_and_an_unknown_one_installs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let distribution = dir.path().join("distribution");
        fs::create_dir(&distribution).unwrap();
        let a = candidate(&distribution, "independent-a");
        let b = candidate(&distribution, "independent-b");
        let catalog = distribution.join("catalog.toml");
        let pin = |path: &Path| hash(&fs::read(path.join(MANIFEST_FILE)).unwrap());
        let data = DistributionCatalog {
            version: 1,
            packages: vec![
                BundledPackage {
                    directory: "independent-a".into(),
                    id: None,
                    digest: pin(&a),
                },
                BundledPackage {
                    directory: "independent-b".into(),
                    id: None,
                    digest: pin(&b),
                },
            ],
        };
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        let mut repository = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        let offered = repository.bundled(&catalog).unwrap();
        assert_eq!(offered.len(), 2);
        let first = offered[0].package.manifest.id.clone();
        let unknown: std::collections::BTreeSet<String> =
            [first.clone(), "not-bundled".into()].into();
        assert!(
            repository
                .install_bundled_chosen(&catalog, &unknown)
                .is_err()
        );
        assert!(repository.installed().unwrap().is_empty());
        let chosen: std::collections::BTreeSet<String> = [first.clone()].into();
        let installed = repository
            .install_bundled_chosen(&catalog, &chosen)
            .unwrap();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].manifest.id, first);
        assert_eq!(repository.installed().unwrap().len(), 1);
        // Unticked again (the installer's Modify): unregistered, its object kept; installing it
        // once more reconciles the same bytes. An id not installed is refused.
        assert!(AllFree.allows(&first).is_ok());
        repository.unregister(&first).unwrap();
        assert!(repository.installed().unwrap().is_empty());
        assert!(repository.unregister(&first).is_err());
        let again = repository
            .install_bundled_chosen(&catalog, &chosen)
            .unwrap();
        assert_eq!(again[0].digest, installed[0].digest);
    }

    #[test]
    fn bundled_catalogue_installs_exact_data_driven_defaults_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let distribution = dir.path().join("distribution");
        fs::create_dir(&distribution).unwrap();
        let a = candidate(&distribution, "independent-a");
        let b = candidate(&distribution, "independent-b");
        let catalog = distribution.join("catalog.toml");
        let pin = |path: &Path| hash(&fs::read(path.join(MANIFEST_FILE)).unwrap());
        let mut data = DistributionCatalog {
            version: 1,
            packages: vec![
                BundledPackage {
                    directory: "independent-a".into(),
                    id: None,
                    digest: pin(&a),
                },
                BundledPackage {
                    directory: "independent-b".into(),
                    id: None,
                    digest: "00".repeat(32),
                },
            ],
        };
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        let mut repository = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        assert!(repository.install_bundled(&catalog).is_err());
        assert!(
            repository.installed().unwrap().is_empty(),
            "Admit every default pin before registering any code"
        );
        data.packages[1].digest = pin(&b);
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        let installed = repository.install_bundled(&catalog).unwrap();
        assert_eq!(installed.len(), 2);
        assert_eq!(repository.install_bundled(&catalog).unwrap().len(), 2);
        assert_eq!(repository.installed().unwrap().len(), 2);
        // The catalogue's id is the package's own: one that is not refuses the catalogue.
        data.packages[1].id = Some("not-its-id".into());
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        assert!(repository.bundled(&catalog).is_err());
        data.packages[1].id = Some("independent-b".into());
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        assert_eq!(repository.bundled(&catalog).unwrap().len(), 2);
        data.packages[1].id = None;
        data.packages[0].directory = "../outside".into();
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        assert!(repository.install_bundled(&catalog).is_err());
        assert_eq!(repository.installed().unwrap().len(), 2);
        fs::write(a.join("bridge.jar"), b"changed artifact").unwrap();
        data.packages[0].directory = "independent-a".into();
        fs::write(&catalog, toml::to_string(&data).unwrap()).unwrap();
        assert!(repository.install_bundled(&catalog).is_err());
        assert_eq!(repository.installed().unwrap().len(), 2);
    }

    #[test]
    fn package_install_is_explicit_idempotent_and_reopens_verified_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let mut store = DirectoryPackages::new(root.clone(), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        assert!(store.installed().unwrap().is_empty());
        assert!(
            store
                .install(source.to_str().unwrap(), "unreviewed")
                .is_err()
        );
        let installed = store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let again = store.review(source.to_str().unwrap()).unwrap();
        assert_eq!(
            store
                .install(source.to_str().unwrap(), &again.review)
                .unwrap()
                .digest,
            installed.digest
        );
        let reopened = DirectoryPackages::new(root.clone(), limits()).unwrap();
        assert_eq!(reopened.installed().unwrap().len(), 1);
        assert_forgery_refused(
            &root.join(OBJECTS).join(installed.digest).join("bridge.jar"),
            b"tampered",
            || reopened.installed().is_ok(),
        );
    }

    thread_local! {
        /// Artifact files hashed by this test's thread.
        pub(super) static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn an_unchanged_installed_package_is_hashed_once_per_process_not_per_read() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let mut store = DirectoryPackages::new(root.clone(), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        // As if installed long ago: a file changed within a tick of the check is verified again.
        let reader = DirectoryPackages::new(root, limits())
            .unwrap()
            .clocked(|| std::time::SystemTime::now() + std::time::Duration::from_secs(5));
        reader.artifacts().unwrap();
        let first = HASHED.with(std::cell::Cell::get);
        // Names, projections, source resolution and each launch read the store again.
        for _ in 0..5 {
            assert_eq!(reader.artifacts().unwrap().len(), 1);
            assert_eq!(reader.installed().unwrap().len(), 1);
        }
        assert_eq!(HASHED.with(std::cell::Cell::get), first);
    }

    /// Write `bytes` over `path` the way a forger would: in place, then put back the write time
    /// (and on Windows the creation time). `false` when the platform refused the write.
    fn forge_in_place(path: &Path, bytes: &[u8]) -> bool {
        let before = fs::metadata(path).unwrap();
        let Ok(mut file) = OpenOptions::new().write(true).open(path) else {
            return false;
        };
        file.set_len(bytes.len() as u64).unwrap();
        file.write_all(bytes).unwrap();
        let times = fs::FileTimes::new().set_modified(before.modified().unwrap());
        #[cfg(windows)]
        let times = {
            use std::os::windows::fs::FileTimesExt as _;
            times.set_created(before.created().unwrap())
        };
        file.set_times(times).unwrap();
        true
    }

    /// A verified file changed after verification is never trusted: either the platform
    /// refuses the write (the file keeps its bytes) or the next read refuses the package.
    fn assert_forgery_refused(path: &Path, bytes: &[u8], read: impl FnOnce() -> bool) {
        let original = fs::read(path).unwrap();
        if forge_in_place(path, bytes) {
            assert!(!read(), "a changed package file was trusted");
        } else {
            assert_eq!(fs::read(path).unwrap(), original);
            assert!(read());
        }
    }

    #[test]
    fn a_package_file_changed_in_place_after_verification_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let mut store = DirectoryPackages::new(root.clone(), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        let installed = store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let reader = DirectoryPackages::new(root.clone(), limits()).unwrap();
        assert_eq!(reader.artifacts().unwrap().len(), 1);
        let artifact = root.join(OBJECTS).join(installed.digest).join("bridge.jar");
        let before = fs::metadata(&artifact).unwrap();
        // Same length, written in place, times put back: only the content differs.
        let mut bytes = fs::read(&artifact).unwrap();
        bytes[0] ^= 1;
        assert_forgery_refused(&artifact, &bytes, || reader.artifacts().is_ok());
        let after = fs::metadata(&artifact).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    }

    #[test]
    fn a_resolved_package_and_its_runtime_are_checked_again_at_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let source = candidate(dir.path(), "recheck-fixture");
        let mut store = DirectoryPackages::in_state(&state, limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        let package = store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let runtime = dir.path().join("runtime");
        fs::write(&runtime, b"reviewed runtime").unwrap();
        let budget = limits().executable_bytes;
        let instance = kyubi_adapter_contract::adapter_capabilities::PackageInstance {
            id: "recheck".into(),
            adapter: package.manifest.id.clone(),
            version: package.manifest.version.clone(),
            digest: package.digest.clone(),
            runtime_profile: Some(kyubi_adapter_contract::installed_sources::RuntimeProfile {
                id: "java".into(),
                executable: runtime.to_str().unwrap().into(),
                sha256: crate::installed_sources::fingerprint(&runtime, budget).unwrap(),
                arguments: vec!["{artifact}".into()],
            }),
            policy: crate::input::parse_toml(crate::installed_sources::DEFAULTS).unwrap(),
            security: crate::bootstrap_policy().unwrap().security,
        };
        let launch =
            crate::installed_sources::resolve_instance(&state, &instance, limits(), budget)
                .unwrap();
        // Every package file and the runtime that runs it; the runtime is what starts.
        assert_eq!(launch.checked.len(), package.manifest.files.len() + 1);
        assert_eq!(
            launch.checked.last().unwrap().path.canonicalize().unwrap(),
            runtime.canonicalize().unwrap()
        );
        for pin in &launch.checked {
            pin.open().unwrap();
        }
        // Swapped after resolution and before the start: the start's check refuses it.
        let artifact = &launch.checked[0];
        assert!(artifact.path.ends_with("bridge.jar"));
        let swapped = dir.path().join("swapped");
        fs::write(&swapped, b"other bytes").unwrap();
        fs::rename(&swapped, &artifact.path).unwrap();
        assert!(artifact.open().is_err());
        let beside = dir.path().join("runtime-replacement");
        fs::write(&beside, b"replaced runtime").unwrap();
        fs::rename(&beside, &runtime).unwrap();
        assert!(launch.checked.last().unwrap().open().is_err());
    }

    /// A runtime reviewed through a link (`/usr/bin/java`, a package manager's folder) is
    /// pinned by the file it names, so every start's check passes and still refuses a link.
    #[test]
    fn a_runtime_reached_through_a_link_resolves_and_its_start_check_passes() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let source = candidate(dir.path(), "linked-runtime");
        let mut store = DirectoryPackages::in_state(&state, limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        let package = store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let real = dir.path().join("real-runtime");
        fs::write(&real, b"reviewed runtime").unwrap();
        let link = dir.path().join("runtime");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(&real, &link).is_err() {
            // This account cannot make links; a copy stands in and the pin is still checked.
            fs::copy(&real, &link).unwrap();
        }
        let budget = limits().executable_bytes;
        let instance = kyubi_adapter_contract::adapter_capabilities::PackageInstance {
            id: "linked".into(),
            adapter: package.manifest.id.clone(),
            version: package.manifest.version.clone(),
            digest: package.digest.clone(),
            runtime_profile: Some(kyubi_adapter_contract::installed_sources::RuntimeProfile {
                id: "java".into(),
                executable: link.to_str().unwrap().into(),
                sha256: crate::installed_sources::fingerprint(&link, budget).unwrap(),
                arguments: vec!["{artifact}".into()],
            }),
            policy: crate::input::parse_toml(crate::installed_sources::DEFAULTS).unwrap(),
            security: crate::bootstrap_policy().unwrap().security,
        };
        let launch =
            crate::installed_sources::resolve_instance(&state, &instance, limits(), budget)
                .unwrap();
        // The start names the runtime as reviewed; the check reads the file it names.
        assert_eq!(launch.executable, link);
        let pin = launch.checked.last().unwrap();
        let named = if fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
        {
            &real
        } else {
            &link
        };
        assert_eq!(
            pin.path.canonicalize().unwrap(),
            named.canonicalize().unwrap()
        );
        for pin in &launch.checked {
            pin.open().unwrap();
        }
    }

    #[test]
    fn native_package_protects_its_entry_without_making_auxiliary_files_executable() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "native-permissions-fixture");
        let manifest_path = source.join(MANIFEST_FILE);
        let mut manifest: AdapterManifest =
            toml::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        manifest.entry = EntryPoint::Native {
            artifact: "bridge.jar".into(),
            arguments: Vec::new(),
        };
        manifest.platforms = vec![format!(
            "{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )];
        let auxiliary = b"inert auxiliary fixture";
        fs::write(source.join("auxiliary.txt"), auxiliary).unwrap();
        manifest.files.push(PackageFile {
            path: "auxiliary.txt".into(),
            sha256: hash(auxiliary),
            bytes: auxiliary.len() as u64,
        });
        fs::write(&manifest_path, toml::to_string(&manifest).unwrap()).unwrap();
        let mut store = DirectoryPackages::new(dir.path().join("installed"), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let artifacts = store.artifacts().unwrap();
        let entry = &artifacts[0].1;
        assert!(entry.is_file());
        assert_eq!(
            fs::read(entry.parent().unwrap().join("auxiliary.txt")).unwrap(),
            auxiliary
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(entry).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(entry.parent().unwrap().join("auxiliary.txt"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
    #[test]
    fn reviewed_data_is_inventory_pinned_and_malformed_text_never_installs() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "runtime-data");
        let manifest_path = source.join(MANIFEST_FILE);
        let mut manifest: AdapterManifest =
            toml::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let text = b"label = 'My reader'\n";
        fs::write(source.join("profile.toml"), text).unwrap();
        manifest.files.push(PackageFile {
            path: "profile.toml".into(),
            sha256: hash(text),
            bytes: text.len() as u64,
        });
        manifest
            .data
            .insert("profile.toml".into(), "profile.toml".into());
        fs::write(&manifest_path, toml::to_string(&manifest).unwrap()).unwrap();
        let mut store = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        assert_eq!(review.package.manifest.data["profile.toml"], "profile.toml");
        let installed = store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let artifact = store.artifacts().unwrap().remove(0).1;
        let environment =
            crate::installed_sources::data_environment(&installed, &artifact).unwrap();
        let pins: std::collections::BTreeMap<String, kyubi_fs::PinnedText> = serde_json::from_str(
            environment[std::ffi::OsStr::new(kyubi_fs::TEXT_PINS_ENV)]
                .to_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            pins["profile.toml"].read().unwrap(),
            std::str::from_utf8(text).unwrap()
        );
        // A changed pinned file never reads; where the verified file is held against writers
        // (Windows) the change itself is refused and the pinned bytes still read.
        match fs::write(
            &pins["profile.toml"].path,
            b"label = 'Changed'
",
        ) {
            Err(_) => assert_eq!(
                pins["profile.toml"].read().unwrap(),
                std::str::from_utf8(text).unwrap()
            ),
            Ok(()) => {
                assert!(pins["profile.toml"].read().is_err());
                fs::write(&pins["profile.toml"].path, text).unwrap();
            }
        }
        let broken = b"label = [";
        fs::write(source.join("profile.toml"), broken).unwrap();
        manifest.version = "2.0.0".into();
        manifest.files.last_mut().unwrap().sha256 = hash(broken);
        manifest.files.last_mut().unwrap().bytes = broken.len() as u64;
        fs::write(&manifest_path, toml::to_string(&manifest).unwrap()).unwrap();
        let cause = store.review(source.to_str().unwrap()).unwrap_err();
        println!("{cause}");
        assert!(cause.to_string().contains("TOML"));
    }
    #[test]
    fn package_review_is_invalidated_by_another_registration() {
        let dir = tempfile::tempdir().unwrap();
        let a = candidate(dir.path(), "fixture-a");
        let b = candidate(dir.path(), "fixture-b");
        let mut store = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        let ra = store.review(a.to_str().unwrap()).unwrap();
        let rb = store.review(b.to_str().unwrap()).unwrap();
        store.install(b.to_str().unwrap(), &rb.review).unwrap();
        assert!(store.install(a.to_str().unwrap(), &ra.review).is_err());
        assert_eq!(store.installed().unwrap().len(), 1);
    }
    #[test]
    fn package_modified_after_review_never_registers() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let mut store = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        fs::write(source.join("bridge.jar"), b"replacement").unwrap();
        assert!(
            store
                .install(source.to_str().unwrap(), &review.review)
                .is_err()
        );
        assert!(store.installed().unwrap().is_empty());
    }
    #[test]
    fn package_storage_accounts_for_interrupted_staging_without_deleting_it() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let orphan = root.join(OBJECTS).join("orphan.pending");
        fs::create_dir_all(&orphan).unwrap();
        fs::write(orphan.join("partial"), vec![0; 5000]).unwrap();
        let mut policy = limits();
        policy.installed_bytes = NonZeroUsize::new(5000).unwrap();
        let mut store = DirectoryPackages::new(root, policy).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        assert!(
            store
                .install(source.to_str().unwrap(), &review.review)
                .is_err()
        );
        assert!(store.installed().unwrap().is_empty());
        assert!(orphan.join("partial").exists());
    }
    #[test]
    fn package_paths_reject_portable_escape_and_device_names() {
        for path in [
            "../bridge",
            "/bridge",
            "a//b",
            "a\\b",
            "C:bridge",
            "con.txt",
            "a/COM1.jar",
            "LPT9",
            "a.",
            "a?b",
            "a|b",
        ] {
            assert!(!package_path(path), "{path}");
        }
        for path in ["bridge.jar", "lib/a-b_1.jar", "com10.jar"] {
            assert!(package_path(path));
        }
    }
    #[test]
    fn package_version_conflicts_and_corrupt_registry_never_replace_a_registration() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let mut store = DirectoryPackages::new(root.clone(), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        store
            .install(source.to_str().unwrap(), &review.review)
            .unwrap();
        let original = fs::read(root.join(REGISTRY)).unwrap();
        let manifest_path = source.join(MANIFEST_FILE);
        let mut manifest: AdapterManifest =
            crate::input::parse_toml(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        manifest.publisher = "different publisher".into();
        fs::write(manifest_path, toml::to_string(&manifest).unwrap()).unwrap();
        assert!(store.review(source.to_str().unwrap()).is_err());
        assert_eq!(fs::read(root.join(REGISTRY)).unwrap(), original);
        fs::write(root.join(REGISTRY), b"not valid = [").unwrap();
        assert!(store.installed().is_err());
        assert!(store.review(source.to_str().unwrap()).is_err());
        assert_eq!(fs::read(root.join(REGISTRY)).unwrap(), b"not valid = [");
    }
    #[test]
    fn package_manifest_refuses_unknown_fields_contracts_and_missing_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let store = DirectoryPackages::new(dir.path().join("managed"), limits()).unwrap();
        let path = source.join(MANIFEST_FILE);
        let raw = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("unknown = true\n{raw}")).unwrap();
        assert!(store.review(source.to_str().unwrap()).is_err());
        let mut manifest: AdapterManifest = crate::input::parse_toml(&raw).unwrap();
        manifest.contract = "source-v4".into();
        fs::write(&path, toml::to_string(&manifest).unwrap()).unwrap();
        assert!(store.review(source.to_str().unwrap()).is_err());
        fs::write(&path, raw).unwrap();
        fs::remove_file(source.join("bridge.jar")).unwrap();
        assert!(store.review(source.to_str().unwrap()).is_err());
    }
    #[test]
    fn package_install_refuses_a_busy_registry_without_queuing() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        fs::create_dir(&root).unwrap();
        let mut store = DirectoryPackages::new(root.clone(), limits()).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        let _other = kyubi_fs::FileLease::acquire(&root.join(REGISTRY)).unwrap();
        assert!(
            store
                .install(source.to_str().unwrap(), &review.review)
                .is_err()
        );
        assert!(store.installed().unwrap().is_empty());
    }
    #[test]
    fn package_entry_budget_is_checked_before_creating_staging_directories() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let mut policy = limits();
        policy.scan_entries = NonZeroUsize::new(2).unwrap();
        let mut store = DirectoryPackages::new(root.clone(), policy).unwrap();
        let review = store.review(source.to_str().unwrap()).unwrap();
        assert!(
            store
                .install(source.to_str().unwrap(), &review.review)
                .is_err()
        );
        assert_eq!(fs::read_dir(root.join(OBJECTS)).unwrap().count(), 0);
        assert!(store.installed().unwrap().is_empty());
    }
    #[test]
    fn package_application_requires_exact_review_and_code_trust_and_replays_safely() {
        let dir = tempfile::tempdir().unwrap();
        let source = candidate(dir.path(), "fixture-a");
        let root = dir.path().join("managed");
        let store = DirectoryPackages::new(root.clone(), limits()).unwrap();
        let mut application = kyubi_integration::PackageManager::new(Box::new(store));
        let review = application.review(source.to_str().unwrap()).unwrap();
        assert!(application.install(&review.review, false).is_err());
        assert!(application.installed().unwrap().is_empty());
        application.cancel();
        assert!(application.install(&review.review, true).is_err());
        let review = application.review(source.to_str().unwrap()).unwrap();
        let installed = application.install(&review.review, true).unwrap();
        assert_eq!(
            application.install(&review.review, true).unwrap().digest,
            installed.digest
        );
        assert_eq!(application.installed().unwrap().len(), 1);
        assert_forgery_refused(
            &root.join(OBJECTS).join(installed.digest).join("bridge.jar"),
            b"tampered",
            || application.install(&review.review, true).is_ok(),
        );
    }
}

/// Installation fixtures shared by the source and destination qualification suites.
#[cfg(feature = "test-support")]
pub mod qualification;
