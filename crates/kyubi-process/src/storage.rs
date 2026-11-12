//! Short data directories with full-identity collision checks.
use std::{
    io,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    fingerprint_prefix: std::num::NonZeroUsize,
}

/// Claim a short fingerprint directory without sharing storage on a collision.
/// Fail closed if another creator has not yet finished its identity publication.
pub fn fingerprint_directory(root: &Path, fingerprint: &str) -> io::Result<PathBuf> {
    let policy: Policy = toml::from_str(include_str!("../../../config/process-storage.toml"))
        .map_err(io::Error::other)?;
    directory(root, fingerprint, policy.fingerprint_prefix.get())
}

fn directory(root: &Path, fingerprint: &str, prefix: usize) -> io::Result<PathBuf> {
    if !root.is_absolute()
        || prefix == 0
        || prefix > fingerprint.len()
        || !fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid storage fingerprint or root",
        ));
    }
    let path = root.join(&fingerprint[..prefix]);
    let claim = || -> io::Result<()> {
        kyubi_fs::create_dir_durable(&path)?;
        kyubi_fs::private_directory(&path)?;
        let identity = path.join("fingerprint");
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&identity)
        {
            Ok(mut file) => {
                file.write_all(fingerprint.as_bytes())?;
                file.sync_all()?;
                kyubi_fs::sync_dir(&path)
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                // Read only the expected identity length, never an unbounded file.
                use io::Read;
                let mut bytes = Vec::new();
                std::fs::File::open(&identity)?
                    .take(fingerprint.len() as u64 + 1)
                    .read_to_end(&mut bytes)?;
                if bytes != fingerprint.as_bytes() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "fingerprint prefix collision or incomplete identity",
                    ));
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    };
    claim()
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    std::fs::canonicalize(&path)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn short_identity_is_stable_and_collision_does_not_merge() {
        let root = tempfile::tempdir().unwrap();
        let first = directory(root.path(), "abc123", 3).unwrap();
        assert_eq!(first.file_name().unwrap(), "abc");
        assert_eq!(first, directory(root.path(), "abc123", 3).unwrap());
        let error = directory(root.path(), "abc456", 3).unwrap_err();
        assert!(error.to_string().contains("collision"));
        assert_eq!(std::fs::read(first.join("fingerprint")).unwrap(), b"abc123");
    }
}
