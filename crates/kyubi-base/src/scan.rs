//! A file from outside (a workbook or mapping file to import) is held in quarantine and checked
//! by the site's scanner before anything parses it. The scanner is an installed package of the
//! scan contract (scan-v1), named in `scan.toml` beside the configuration; it gets the file's
//! bytes and answers clean, flagged or unavailable.
//!
//! - Clean: the file leaves quarantine and is parsed.
//! - Flagged: it is never parsed; it stays in `quarantine/flagged` with what was found.
//! - Unavailable: it is not parsed now; it waits in `quarantine/held` until a scanner answers.
//! - No `scan.toml`: the site has no scanner. The file is parsed, and the import says so.
//!
//! The bytes scanned are the bytes parsed: the file is read once.
use anyhow::{Context as _, Result, anyhow};
use kyubi_adapter_contract::adapter_scan::{SCAN_ARGUMENT, SETTINGS_ENV, Verdict};
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};

/// The file beside the configuration that names the site's scanner.
pub const FILE: &str = "scan.toml";

/// `scan.toml`: the pinned scanner package and its settings.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScanFile {
    package: String,
    version: String,
    digest: String,
    #[serde(default)]
    settings: toml::Table,
}

/// Something that gives a verdict on a file's bytes.
pub trait Scanner {
    /// The verdict on these bytes.
    fn scan(&self, bytes: &[u8]) -> Verdict;
}

/// The installed scanner package, started once per file in a bounded child process.
struct PackageScanner {
    launch: kyubi_config::installed_sources::PackageLaunch,
    settings: String,
    limits: kyubi_sandbox::Limits,
}

impl Scanner for PackageScanner {
    fn scan(&self, bytes: &[u8]) -> Verdict {
        let mut args = self.launch.arguments.clone();
        args.push(SCAN_ARGUMENT.into());
        let mut env: Vec<_> = self.launch.data_environment.clone().into_iter().collect();
        env.push((SETTINGS_ENV.into(), self.settings.clone().into()));
        let unavailable = |reason: String| Verdict::Unavailable { reason };
        // Started once per file, long after it was resolved: its bytes are checked again
        // right before each start and held across the run.
        // The sandbox starts the scanner by its path (it owns that start), so here the start
        // is the check and the hold, not the Linux start from the open file.
        let Ok(_held) = kyubi_process::Checked::hold(&self.launch.checked) else {
            return unavailable("the scanner package changed since review".into());
        };
        match kyubi_sandbox::run_with(&self.launch.executable, &args, &env, bytes, self.limits) {
            Ok(out) => serde_json::from_slice(&out)
                .unwrap_or_else(|_| unavailable("the scanner's answer is not a verdict".into())),
            Err(e) => unavailable(e.to_string()),
        }
    }
}

/// Whether, and by whom, a file was let through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// A scanner found nothing.
    Clean {
        /// The scanner, as it names itself.
        by: String,
    },
    /// The site has no scanner.
    NotScanned,
}

fn place(quarantine: &Path, part: &str, digest: &str) -> Result<PathBuf> {
    let folder = quarantine.join(part);
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("cannot make {}", folder.display()))?;
    Ok(folder.join(format!("{digest}.bin")))
}

/// Hold `bytes` in `quarantine`, ask `scanner`, and let them through only when clean.
///
/// # Errors
/// Flagged (kept in `flagged`), the scanner could not say (kept in `held`), or the quarantine
/// folder cannot be written.
pub fn admit(
    quarantine: &Path,
    scanner: Option<&dyn Scanner>,
    name: &str,
    bytes: &[u8],
) -> Result<Admitted> {
    let Some(scanner) = scanner else {
        return Ok(Admitted::NotScanned);
    };
    let digest: String = kyubi_fs::hex::encode(&Sha256::digest(bytes));
    let held = place(quarantine, "held", &digest)?;
    kyubi_fs::save(&held, bytes).with_context(|| format!("cannot hold {name} in quarantine"))?;
    match scanner.scan(bytes) {
        Verdict::Clean { by } => {
            let _ = std::fs::remove_file(&held);
            Ok(Admitted::Clean { by })
        }
        Verdict::Flagged { found } => {
            let flagged = place(quarantine, "flagged", &digest)?;
            kyubi_fs::rename(&held, &flagged)
                .with_context(|| format!("cannot set {name} aside"))?;
            let note = flagged.with_extension("txt");
            let _ = kyubi_fs::save(&note, format!("{name}\n{found}\n").as_bytes());
            Err(anyhow!(
                "{name} was not imported: the scanner found {found}; it is kept in {}",
                flagged.display()
            ))
        }
        Verdict::Unavailable { reason } => Err(anyhow!(
            "{name} was not imported: the scanner could not check it ({reason}); it waits in {}",
            held.display()
        )),
    }
}

fn scanner(config: &Path) -> Result<Option<PackageScanner>> {
    let path = config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let file: ScanFile =
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
    let policy = kyubi_collector::settings::effective(config)?;
    let launch = kyubi_config::installed_sources::resolve_native(
        &kyubi_collector::state::dir(config),
        &file.package,
        &file.version,
        &file.digest,
        policy.packages,
    )
    .map_err(|e| anyhow!("the scanner {} cannot be started: {e}", file.package))?;
    if launch.package.manifest.resources != kyubi_adapter_contract::adapter::ResourceKind::Scan {
        return Err(anyhow!("{} is not a scanner package", file.package));
    }
    Ok(Some(PackageScanner {
        launch,
        settings: toml::to_string(&file.settings)?,
        limits: kyubi_sandbox::Limits::shipped().map_err(|e| anyhow!("{e}"))?,
    }))
}

/// Read a file from outside once, have the site's scanner check it, and return its bytes when
/// they may be parsed. Says on standard error whether it was scanned.
///
/// # Errors
/// The file cannot be read, is flagged, the scanner could not say, or its settings are wrong.
pub(crate) fn outside_file(config: &Path, path: &Path) -> Result<Vec<u8>> {
    let limit = kyubi_collector::settings::effective(config)?
        .runtime
        .runtime_input_max_bytes;
    let bytes = kyubi_fs::read_bounded(path, limit)
        .with_context(|| format!("cannot read {}", path.display()))?;
    // Kyubi's own files (a draft the screens wrote in its state folder) did not come from outside.
    let state = kyubi_collector::state::dir(config);
    if let (Ok(file), Ok(state)) = (path.canonicalize(), state.canonicalize())
        && file.starts_with(&state)
    {
        return Ok(bytes);
    }
    let scanner = scanner(config)?;
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let quarantine = kyubi_collector::state::dir(config).join("quarantine");
    match admit(
        &quarantine,
        scanner.as_ref().map(|s| s as &dyn Scanner),
        &name,
        &bytes,
    )? {
        Admitted::Clean { by } => eprintln!("{name}: scanned by {by}, nothing found."),
        Admitted::NotScanned => {
            eprintln!("{name}: not scanned: this site has no scanner ({FILE}).");
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    struct Fixed(Verdict);
    impl Scanner for Fixed {
        fn scan(&self, _: &[u8]) -> Verdict {
            self.0.clone()
        }
    }

    #[test]
    fn only_a_clean_file_comes_out_of_quarantine() {
        let dir = tempfile::tempdir().unwrap();
        let q = dir.path();
        let clean = Fixed(Verdict::Clean {
            by: "fixture 1".into(),
        });
        assert_eq!(
            admit(q, Some(&clean), "a.xlsx", b"ok").unwrap(),
            Admitted::Clean {
                by: "fixture 1".into()
            }
        );
        assert_eq!(std::fs::read_dir(q.join("held")).unwrap().count(), 0);
        // Flagged: never let through, kept aside with what was found.
        let flagged = Fixed(Verdict::Flagged {
            found: "Eicar-Test-Signature".into(),
        });
        let said = admit(q, Some(&flagged), "b.xlsx", b"bad")
            .unwrap_err()
            .to_string();
        assert!(said.contains("found Eicar-Test-Signature"), "{said}");
        let kept: Vec<_> = std::fs::read_dir(q.join("flagged")).unwrap().collect();
        assert_eq!(kept.len(), 2);
        // No answer: not let through, waits in held.
        let down = Fixed(Verdict::Unavailable {
            reason: "the scanner is not running".into(),
        });
        let said = admit(q, Some(&down), "c.xlsx", b"maybe")
            .unwrap_err()
            .to_string();
        assert!(said.contains("could not check it"), "{said}");
        assert_eq!(std::fs::read_dir(q.join("held")).unwrap().count(), 1);
        // No scanner at all: let through, and said.
        assert_eq!(
            admit(q, None, "d.xlsx", b"x").unwrap(),
            Admitted::NotScanned
        );
    }
}
