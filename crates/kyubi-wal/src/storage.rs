//! The file operations the WAL needs, behind a trait so tests can inject faults.
//!
//! [`OsStorage`] is the real implementation. Its `sync_data` is `fdatasync` on
//! Linux and `fcntl(F_FULLFSYNC)` on macOS (std's implementation), so data has
//! reached the device, not just the drive's cache, when it returns. Windows
//! uses FlushFileBuffers through std; namespace publication follows ADR 0021.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::FileExt;
#[cfg(windows)]
use std::os::windows::fs::FileExt;
use std::path::Path;

use crate::fs_kind;

pub trait Storage: Send + Sync {
    /// Creates `path`, failing if it exists, opened for reading and writing.
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn StorageFile>>;

    /// Opens an existing file for reading and writing.
    fn open_rw(&self, path: &Path) -> io::Result<Box<dyn StorageFile>>;

    /// Atomically renames `from` to `to` within one directory.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Makes `dir`'s entries (creations, renames, removals) durable.
    fn sync_dir(&self, dir: &Path) -> io::Result<()>;

    /// Opens an existing file for reading only.
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn StorageFile>>;

    /// Creates `dir` and its parents if missing.
    fn create_dir_all(&self, dir: &Path) -> io::Result<()>;

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<String>>;

    /// Takes the exclusive lock held in the file at `path`, creating it if
    /// needed. Fails with [`io::ErrorKind::WouldBlock`] if another holder has
    /// it. The lock is released when the returned guard is dropped.
    fn lock_exclusive(&self, path: &Path) -> io::Result<Box<dyn LockGuard>>;

    /// The type of file system `dir` is on, e.g. `ext4`, `apfs`, `nfs`.
    fn filesystem(&self, dir: &Path) -> io::Result<String>;

    /// Whether what one open verified may be taken up by a later open in this process: true
    /// only for the operating system's files (audit N11). Default false.
    fn remembered(&self) -> bool {
        false
    }
}

/// Holds a lock until dropped.
pub trait LockGuard: Send + Sync {}

/// One open file. Writes are positional, so a failed write never leaves a
/// cursor in an unknown place.
pub trait StorageFile: Send {
    /// Writes all of `buf` at `offset`. On error, any prefix may have been written.
    fn write_all_at(&mut self, buf: &[u8], offset: u64) -> io::Result<()>;

    fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()>;

    /// Truncates or extends the file to `len` bytes.
    fn set_len(&mut self, len: u64) -> io::Result<()>;

    /// Makes written data durable (`fdatasync` / `F_FULLFSYNC` / `FlushFileBuffers`).
    fn sync_data(&mut self) -> io::Result<()>;

    /// The file's current size in bytes.
    fn size(&self) -> io::Result<u64>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct OsStorage;

impl Storage for OsStorage {
    fn remembered(&self) -> bool {
        true
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)?;
        Ok(Box::new(OsFile(file)))
    }

    fn open_rw(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Box::new(OsFile(file)))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        kyubi_fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        kyubi_fs::sync_dir(dir)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        Ok(Box::new(OsFile(File::open(path)?)))
    }

    fn create_dir_all(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)
    }

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<String>> {
        std::fs::read_dir(dir)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    fn lock_exclusive(&self, path: &Path) -> io::Result<Box<dyn LockGuard>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Box::new(OsLock { file })),
            Err(TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "lock is held by another writer",
            )),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    fn filesystem(&self, dir: &Path) -> io::Result<String> {
        fs_kind::probe(dir)
    }
}

/// An `flock`-style lock on an open file. Unlocked when dropped, before the file is closed: a
/// child another thread is starting holds a copy of the open file until its program starts,
/// and would otherwise keep the lock past its owner.
struct OsLock {
    file: File,
}

impl Drop for OsLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl LockGuard for OsLock {}

struct OsFile(File);

impl StorageFile for OsFile {
    fn write_all_at(&mut self, buf: &[u8], offset: u64) -> io::Result<()> {
        #[cfg(unix)]
        {
            self.0.write_all_at(buf, offset)
        }
        #[cfg(windows)]
        {
            positional_write(buf, offset, |bytes, at| self.0.seek_write(bytes, at))
        }
    }

    fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        #[cfg(unix)]
        {
            self.0.read_exact_at(buf, offset)
        }
        #[cfg(windows)]
        {
            positional_read(buf, offset, |bytes, at| self.0.seek_read(bytes, at))
        }
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        self.0.set_len(len)
    }

    fn sync_data(&mut self) -> io::Result<()> {
        self.0.sync_data()
    }

    fn size(&self) -> io::Result<u64> {
        Ok(self.0.metadata()?.len())
    }
}

// Windows positional operations may complete partially. Retry only interrupted
// reads/writes, never flushes. Check the entire offset range before touching I/O.
#[cfg(any(windows, test))]
fn positional_write(
    mut bytes: &[u8],
    mut offset: u64,
    mut write: impl FnMut(&[u8], u64) -> io::Result<usize>,
) -> io::Result<()> {
    offset
        .checked_add(bytes.len() as u64)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "offset overflow"))?;
    while !bytes.is_empty() {
        match write(bytes, offset) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                bytes = &bytes[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
#[cfg(any(windows, test))]
fn positional_read(
    mut bytes: &mut [u8],
    mut offset: u64,
    mut read: impl FnMut(&mut [u8], u64) -> io::Result<usize>,
) -> io::Result<()> {
    offset
        .checked_add(bytes.len() as u64)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "offset overflow"))?;
    while !bytes.is_empty() {
        match read(bytes, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                bytes = &mut bytes[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod platform_tests {
    use super::*;
    #[test]
    fn short_and_interrupted_operations_complete_at_correct_offsets() {
        let mut stored = Vec::new();
        let mut calls = 0;
        positional_write(b"abcd", 9, |b, at| {
            calls += 1;
            if calls == 1 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            assert_eq!(at, 9 + stored.len() as u64);
            stored.push(b[0]);
            Ok(1)
        })
        .unwrap();
        let mut out = [0; 4];
        let mut interrupted = false;
        positional_read(&mut out, 9, |b, at| {
            if !interrupted {
                interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            b[0] = stored[(at - 9) as usize];
            Ok(1)
        })
        .unwrap();
        assert_eq!(&out, b"abcd");
    }
    #[test]
    fn zero_and_failed_operations_are_not_silently_accepted() {
        assert_eq!(
            positional_write(b"a", 0, |_, _| Ok(0)).unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
        assert_eq!(
            positional_read(&mut [0], 0, |_, _| Ok(0))
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            positional_write(b"a", u64::MAX, |_, _| panic!("must not write"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            positional_read(&mut [0], 0, |_, _| Err(
                io::ErrorKind::PermissionDenied.into()
            ))
            .unwrap_err()
            .kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod lock_tests {
    use super::*;

    /// The review's repro on the WAL's lock: taken and dropped for 5 s while four threads start
    /// `true`; nobody else holds it, so no take may be refused.
    #[test]
    fn the_log_lock_taken_again_and_again_while_children_start_is_never_found_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("LOCK");
        let (taken, refused) = kyubi_fs::lease_stress(std::time::Duration::from_secs(5), || {
            match OsStorage.lock_exclusive(&path) {
                Ok(lock) => {
                    drop(lock);
                    true
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => false,
                Err(e) => panic!("{e}"),
            }
        });
        eprintln!("WAL OsLock: {taken} takes, {refused} refused");
        assert!(taken > 0);
        assert_eq!(
            refused, 0,
            "{refused} of {taken} takes refused with nobody holding it"
        );
    }
}

/// Gives a file just made to whoever must own it afterwards (the offline `kyubi people` change
/// is made by root or an elevated Administrator, and the service account must be able to
/// append and rename what it leaves). The default does nothing.
pub trait FileOwner: Send + Sync {
    /// Hand `path` over; an error makes the creation fail.
    ///
    /// # Errors
    /// The file cannot be given away.
    fn own(&self, path: &Path) -> io::Result<()>;
}

/// The operating system's files, each handed to a [`FileOwner`] as it is made: a file made
/// under a temporary name is given away before it is renamed into place; one made in place
/// is given away on creation. The log's format and writer are the same as with [`OsStorage`].
pub struct OwnedStorage {
    owner: std::sync::Arc<dyn FileOwner>,
}

impl OwnedStorage {
    pub fn new(owner: std::sync::Arc<dyn FileOwner>) -> Self {
        Self { owner }
    }
}

impl Storage for OwnedStorage {
    fn remembered(&self) -> bool {
        true
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        let file = OsStorage.create_new(path)?;
        if let Err(e) = self.owner.own(path) {
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        Ok(file)
    }

    fn open_rw(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        OsStorage.open_rw(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.owner.own(from)?;
        OsStorage.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        OsStorage.remove_file(path)
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        OsStorage.sync_dir(dir)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        OsStorage.open_read(path)
    }

    fn create_dir_all(&self, dir: &Path) -> io::Result<()> {
        let existed = dir.exists();
        OsStorage.create_dir_all(dir)?;
        if !existed {
            self.owner.own(dir)?;
        }
        Ok(())
    }

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<String>> {
        OsStorage.list_dir(dir)
    }

    fn lock_exclusive(&self, path: &Path) -> io::Result<Box<dyn LockGuard>> {
        let existed = path.exists();
        let guard = OsStorage.lock_exclusive(path)?;
        if !existed {
            self.owner.own(path)?;
        }
        Ok(guard)
    }

    fn filesystem(&self, dir: &Path) -> io::Result<String> {
        OsStorage.filesystem(dir)
    }
}
