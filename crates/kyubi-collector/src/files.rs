//! Safe file writes and the lock that keeps two writers of one file apart, shared by the
//! engine and the commands (moved from mapping_export unchanged; refactor R1).
use anyhow::{Context as _, anyhow};
use std::path::{Path, PathBuf};

/// Holds the exclusive lock on a destination file for as long as it lives: the lock is on a
/// sidecar `<name>.lock` in the same folder (the destination itself is replaced by a rename, so
/// a lock on it would not outlive the write). The sidecar stays; it is empty.
#[derive(Debug)]
pub struct DestinationLock {
    _lease: kyubi_fs::FileLease,
    /// The destination it holds.
    path: PathBuf,
}

impl DestinationLock {
    /// Whether this is the lock of `path`.
    pub fn holds(&self, path: &Path) -> bool {
        self.path == path
    }
}

/// Takes the exclusive lock for exports to `path`. A second export to the same file, while one
/// is running, fails at once with a message that says so, rather than reading the old file
/// while the first is about to replace it.
pub fn lock_destination(path: &Path) -> anyhow::Result<DestinationLock> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("{} is not a file name", path.display()))?;
    let mut lock_name = name.to_os_string();
    lock_name.push(".lock");
    let lock_path = path.with_file_name(lock_name);
    match kyubi_fs::FileLease::acquire(path) {
        Ok(lease) => Ok(DestinationLock {
            _lease: lease,
            path: path.to_owned(),
        }),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Err(anyhow!(
            "another export to {} is running (it holds {}); wait for it to finish, then run this again",
            path.display(),
            lock_path.display()
        )),
        Err(e) => Err(e).with_context(|| format!("cannot lock {}", lock_path.display())),
    }
}

/// Creates a new file next to `path` that no other export, in this process or another, uses.
pub fn create_temporary(path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    kyubi_fs::create_temporary(path)
}

/// Writes `bytes` to `path` through a temporary file of its own in the same folder, so a failure
/// leaves the old file as it was.
pub fn save(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    kyubi_fs::save(path, bytes).with_context(|| format!("cannot write {}", path.display()))
}
