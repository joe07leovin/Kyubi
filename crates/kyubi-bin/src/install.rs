//! The role this box was installed as: `install.toml` in the program folder, written by the
//! installer (`[install] profile = "<key of profiles.toml>"`). Without the file the program runs
//! every role it carries, as before. A file that cannot be read or named no profile stops the
//! program with the reason, never runs it as something else.

use std::path::Path;

use anyhow::Context as _;
use serde::Deserialize;

/// The file's name in the program folder.
pub const FILE: &str = "install.toml";
/// The largest file read.
const BYTES: usize = 4096;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    install: Install,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Install {
    profile: String,
}

/// The installed profile of the running program, if an installer chose one.
pub fn profile() -> anyhow::Result<Option<String>> {
    read(&kyubi_host::update::program_folder()?.join(FILE))
}

/// The profile named in `path`; none when the file does not exist.
pub fn read(path: &Path) -> anyhow::Result<Option<String>> {
    let bytes = match kyubi_fs::read_bounded(
        path,
        std::num::NonZeroUsize::new(BYTES).context("a literal cap")?,
    ) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let file: File = toml::from_str(std::str::from_utf8(&bytes)?)
        .with_context(|| format!("{} is not an install file", path.display()))?;
    Ok(Some(file.install.profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_file_names_one_profile_or_is_refused() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let path = dir.path().join(FILE);
        assert_eq!(read(&path).ok().flatten(), None);
        std::fs::write(&path, "[install]\nprofile = \"edge-screen\"\n")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read(&path).ok().flatten().as_deref(), Some("edge-screen"));
        for bad in [
            "profile = \"edge\"",
            "[install]\nprofile = 1",
            "[install]\nprofile = \"edge\"\nrun = \"x\"",
            "\u{0}",
        ] {
            std::fs::write(&path, bad).unwrap_or_else(|e| panic!("{e}"));
            assert!(read(&path).is_err(), "{bad:?}");
        }
        std::fs::write(&path, "x".repeat(BYTES + 1)).unwrap_or_else(|e| panic!("{e}"));
        assert!(read(&path).is_err());
    }
}
