//! Platform-specific file publication shared by storage adapters.
//!
//! Unix publishes with rename followed by parent-directory fsync. Windows
//! publishes after file flush, using write-through MoveFileExW or a POSIX
//! replacement when a reader holds the destination open.
//! See ADR 0021 for the Windows durability contract and its limitations.
use std::io;
use std::path::Path;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

/// Replaces a file without first deleting its destination.
/// On Windows it first attempts a write-through move, then POSIX replacement
/// for sharing/access conflicts; no remove-first publication is used.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::rename(from, to)
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(from, to)
    }
}

/// Completes directory publication after files have been flushed and renamed.
/// Unix flushes directory entries. Windows has no equivalent unprivileged
/// directory fsync: publication is performed by `rename` instead.
/// On Windows this hook validates the directory, and does not claim to flush it.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        if !dir.metadata()?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "publication parent is not a directory",
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(dir)?.sync_all()
    }
}

/// Identifies a Windows local fixed volume; remote/removable volumes are
/// deliberately not reported as trusted NTFS.
#[cfg(windows)]
pub fn filesystem(dir: &Path) -> io::Result<String> {
    windows::filesystem(dir)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn replace_open_destination_and_unicode_path() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("温度.json");
        std::fs::write(&dest, b"old").unwrap();
        let old_reader = std::fs::File::open(&dest).unwrap();
        let temp = dir.path().join("温度.tmp");
        let mut file = std::fs::File::create(&temp).unwrap();
        file.write_all(b"new").unwrap();
        file.sync_all().unwrap();
        drop(file);
        rename(&temp, &dest).unwrap();
        sync_dir(dir.path()).unwrap();
        assert_eq!(std::fs::read(dest).unwrap(), b"new");
        drop(old_reader);
    }
    #[test]
    fn failed_publication_preserves_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("state");
        std::fs::write(&dest, b"old").unwrap();
        assert!(rename(&dir.path().join("missing"), &dest).is_err());
        assert_eq!(std::fs::read(dest).unwrap(), b"old");
    }
}

#[cfg(all(test, windows))]
#[allow(clippy::unwrap_used)]
mod windows_tests {
    #[test]
    fn local_ntfs_detection_is_not_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let kind = super::filesystem(dir.path()).unwrap();
        // Windows CI runs on a local NTFS volume. Other volume types are named,
        // but only NTFS is admitted by the WAL's durability policy.
        assert_ne!(kind, "unknown");
        assert!(!kind.is_empty());
    }
}
