//! Protected file publication and bounded regular-file admission shared by adapters.
//!
//! Unix publishes with rename followed by parent-directory fsync. Windows
//! publishes after file flush, using write-through MoveFileExW or a POSIX
//! replacement when a reader holds the destination open.
//! See ADR 0021 for the Windows durability contract and its limitations.
use std::io;
use std::path::Path;

/// Measured filesystem bytes; caller availability may differ from total free space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeBytes {
    pub total: u64,
    /// Free space including space reserved for privileged users.
    pub free: u64,
    /// Bytes available to this caller.
    pub available: u64,
}
/// Observe the actual existing directory's filesystem without scanning its contents.
pub fn volume_bytes(directory: &Path) -> io::Result<VolumeBytes> {
    if !directory.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "storage directory is unavailable",
        ));
    }
    #[cfg(windows)]
    let bytes = windows::volume_bytes(directory)?;
    #[cfg(unix)]
    let bytes = {
        let stats = rustix::fs::statvfs(directory)?;
        let multiply = |blocks: u64| {
            blocks
                .checked_mul(stats.f_frsize)
                .ok_or_else(|| io::Error::other("filesystem byte count overflow"))
        };
        VolumeBytes {
            total: multiply(stats.f_blocks)?,
            free: multiply(stats.f_bfree)?,
            available: multiply(stats.f_bavail)?,
        }
    };
    #[cfg(not(any(windows, unix)))]
    return Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "filesystem capacity is unsupported",
    ));
    #[cfg(any(windows, unix))]
    {
        if bytes.total == 0 || bytes.free > bytes.total || bytes.available > bytes.total {
            return Err(io::Error::other("invalid filesystem byte counts"));
        }
        Ok(bytes)
    }
}

/// Restrict a private file to the current owner on supported platforms.
/// Windows installs a protected DACL for the actual process user SID.
pub fn owner_only(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::owner_only(path)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "private-file permissions are unsupported",
        ))
    }
}

/// Restrict an installed executable to the current owner, retaining execution
/// permission on Unix. The permission mask is a security invariant, not tuning.
pub fn executable_owner_only(path: &Path) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "executable must be a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        owner_only(path)
    }
}

/// Protect an existing private-key directory before any secret bytes are created.
/// New child files inherit only the current user's access on Windows.
pub fn private_directory(path: &Path) -> io::Result<()> {
    if !path.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "private directory is missing",
        ));
    }
    #[cfg(windows)]
    {
        windows::private_directory(path)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "private-directory permissions are unsupported",
        ))
    }
}

/// Local exclusive ownership using the existing `<destination>.lock` convention.
///
/// The lock belongs to the open file, and a child process another thread is starting holds a
/// copy of every open file until its program starts. Closing the file alone would leave the
/// lock held by that copy, so a next owner found it taken. Dropping the lease unlocks first,
/// which releases it for every copy.
#[derive(Debug)]
pub struct FileLease {
    file: std::fs::File,
}

impl Drop for FileLease {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
impl FileLease {
    /// Acquire without a waiting queue; network/distributed leases are unsupported.
    pub fn acquire(path: &Path) -> io::Result<Self> {
        let file = Self::open(path)?;
        file.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => {
                io::Error::new(io::ErrorKind::WouldBlock, "destination already owned")
            }
            std::fs::TryLockError::Error(error) => error,
        })?;
        Ok(Self { file })
    }

    /// Acquire, waiting while another owner holds it: for a step that every owner keeps short
    /// (making a file that must be made once), never for one a person waits on.
    pub fn wait(path: &Path) -> io::Result<Self> {
        let file = Self::open(path)?;
        file.lock()?;
        Ok(Self { file })
    }

    fn open(path: &Path) -> io::Result<std::fs::File> {
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "missing lock destination")
        })?;
        let mut name = name.to_os_string();
        name.push(".lock");
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_file_name(name))
    }
}
/// Create missing directories and flush each new parent entry before use.
pub fn create_dir_durable(dir: &Path) -> io::Result<()> {
    let mut missing = Vec::new();
    let mut level = dir;
    while !level.exists() {
        missing.push(level);
        match level.parent() {
            Some(parent) => level = parent,
            None => break,
        }
    }
    for new in missing.iter().rev() {
        match std::fs::create_dir(new) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
        if let Some(parent) = new.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            sync_dir(parent)?;
        }
    }
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

pub mod calendar;
pub mod free_space;
pub mod hex;

/// Evidence that a regular file still has the bytes it had when this was taken, made of
/// something the file's writer cannot put back: on Unix the change time (set by the kernel on
/// every write, rename or metadata change) with length, write time and identity; on Windows a
/// handle that refuses writers while held, with the file id (a rename or delete is allowed, so
/// held folders stay removable, and leaves no file with that id at the path). Creation
/// and write times are not used: on Windows both, and the NTFS change time, can be set back
/// by anyone allowed to write the file.
#[derive(Debug)]
pub struct Unchanged {
    #[cfg(unix)]
    stamp: (u64, Option<std::time::SystemTime>, (i64, i64), (u64, u64)),
    #[cfg(windows)]
    held: windows::Held,
}
impl Unchanged {
    /// Take the evidence before reading the file, at `now`. `None` where it cannot be trusted;
    /// the caller then reads the file whole again each time. That is where the platform offers
    /// none, and on Unix where the file's last change is not yet older than a timestamp tick at
    /// `now` (the racy-git rule, see [`settled`]): a write in the same tick, with the write
    /// time put back, leaves length, times and identity as they were, so such evidence could
    /// never tell it apart, however late it is checked. On Windows the kept handle refuses
    /// every writer, so evidence is always given.
    pub fn take(path: &Path, now: std::time::SystemTime) -> io::Result<Option<Self>> {
        #[cfg(unix)]
        {
            let stamp = unix_stamp(path)?;
            Ok(settled(stamp.1, stamp.2, now).then_some(Self { stamp }))
        }
        #[cfg(windows)]
        {
            let _ = now;
            Ok(Some(Self {
                held: windows::Held::take(path)?,
            }))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (path, now);
            Ok(None)
        }
    }
    /// Whether an open handle is the file this was taken of, with the bytes it had then (the
    /// handle itself, not whatever is at the path now). Any doubt is `false`.
    pub fn describes(&self, file: &std::fs::File) -> bool {
        #[cfg(unix)]
        {
            file.metadata()
                .ok()
                .and_then(|meta| stamp_of(&meta).ok())
                .is_some_and(|stamp| stamp == self.stamp)
        }
        #[cfg(windows)]
        {
            self.held.is(file)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = file;
            false
        }
    }
    /// Whether `path` is still the same file with the bytes it had when this was taken. Any
    /// doubt (an error, another file at the path) is `false`.
    pub fn holds(&self, path: &Path) -> bool {
        #[cfg(unix)]
        {
            unix_stamp(path).is_ok_and(|stamp| stamp == self.stamp)
        }
        #[cfg(windows)]
        {
            self.held.holds(path)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            false
        }
    }
}
#[cfg(unix)]
#[allow(clippy::type_complexity)]
fn unix_stamp(
    path: &Path,
) -> io::Result<(u64, Option<std::time::SystemTime>, (i64, i64), (u64, u64))> {
    let meta = std::fs::symlink_metadata(path)?;
    stamp_of(&meta)
}
/// The racy-git rule for [`Unchanged::take`]: the latest of the write and change times is
/// more than one timestamp tick before `now`, so any later change gets a later change time.
/// The tick is not known per file system (ext3, HFS+, FAT and SMB count whole seconds; others
/// a coarse kernel clock), so the coarsest, one second, is assumed.
#[cfg_attr(not(unix), allow(dead_code))]
fn settled(
    modified: Option<std::time::SystemTime>,
    changed: (i64, i64),
    now: std::time::SystemTime,
) -> bool {
    use std::time::{Duration, UNIX_EPOCH};
    let tick = Duration::from_secs(1);
    let (Ok(seconds), Ok(nanos)) = (u64::try_from(changed.0), u32::try_from(changed.1)) else {
        return false;
    };
    let changed = UNIX_EPOCH + Duration::new(seconds, nanos);
    let latest = modified.map_or(changed, |modified| modified.max(changed));
    now.duration_since(latest).is_ok_and(|age| age > tick)
}
#[cfg(unix)]
#[allow(clippy::type_complexity)]
fn stamp_of(
    meta: &std::fs::Metadata,
) -> io::Result<(u64, Option<std::time::SystemTime>, (i64, i64), (u64, u64))> {
    use std::os::unix::fs::MetadataExt as _;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok((
        meta.len(),
        meta.modified().ok(),
        (meta.ctime(), meta.ctime_nsec()),
        (meta.dev(), meta.ino()),
    ))
}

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

/// Create a new file of its own beside `path` (`.<name>.<pid>.<n>.tmp`), never an existing one.
pub fn create_temporary(path: &Path) -> io::Result<(std::path::PathBuf, std::fs::File)> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("not a file name"))?
        .to_string_lossy()
        .into_owned();
    loop {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temporary = path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// The one safe-save: write `bytes` to a temporary file of its own beside `path`, flush it,
/// rename it over `path`, then flush the folder, so a failure or a crash leaves the old file or
/// the new one, never a mix. Every file save in Kyubi goes through here (architecture test).
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(path, bytes, Publish::Durable)
}

/// [`save`] for a file only its owner may read: the temporary is owner-only before the bytes
/// are written, so they are never readable by others, not even for a moment.
pub fn save_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(path, bytes, Publish::Private)
}

/// Replace `path` atomically without flushing: for a file rebuilt from the log or the run when
/// lost (a status snapshot, a hint). A crash may leave the old file, never a mix.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(path, bytes, Publish::Replace)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Publish {
    Durable,
    Private,
    Replace,
}

fn publish(path: &Path, bytes: &[u8], how: Publish) -> io::Result<()> {
    use std::io::Write as _;
    let (temporary, mut file) = create_temporary(path)?;
    let written = (if how == Publish::Private {
        owner_only(&temporary)
    } else {
        Ok(())
    })
    .and_then(|()| file.write_all(bytes))
    .and_then(|()| {
        if how == Publish::Replace {
            Ok(())
        } else {
            file.sync_all()
        }
    });
    drop(file);
    written
        .and_then(|()| rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })?;
    if how == Publish::Replace {
        return Ok(());
    }
    match path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => sync_dir(dir),
        None => sync_dir(Path::new(".")),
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

/// A new directory of new files, published whole or not at all: [`NewDir::claim`] makes the
/// directory (an existing one is refused, never replaced or added to), each file is staged
/// beside it ([`NewDir::stage`]) and only [`NewDir::publish`] moves them in and flushes the
/// directory and its parent. Dropped unpublished, it removes what it staged and made.
#[derive(Debug)]
pub struct NewDir {
    dir: std::path::PathBuf,
    /// Each staged file and the name it takes in the directory.
    staged: Vec<(std::path::PathBuf, std::path::PathBuf)>,
    published: bool,
}

impl NewDir {
    /// Make `dir`, which must not exist.
    ///
    /// # Errors
    /// `dir` exists (`AlreadyExists`), its parent does not, or it cannot be made.
    pub fn claim(dir: &Path) -> io::Result<Self> {
        if dir.file_name().is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a new directory needs a name of its own",
            ));
        }
        std::fs::create_dir(dir)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            staged: Vec::new(),
            published: false,
        })
    }

    /// The directory claimed.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// A new file that becomes `name` in the directory when it is published. The caller writes
    /// it and syncs it before [`NewDir::publish`].
    ///
    /// # Errors
    /// `name` is not one plain file name, is staged already, or the file cannot be made.
    pub fn stage(&mut self, name: &str) -> io::Result<std::fs::File> {
        let plain = matches!(
            Path::new(name).components().collect::<Vec<_>>().as_slice(),
            [std::path::Component::Normal(part)] if *part == std::ffi::OsStr::new(name)
        );
        if !plain {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name:?} is not a plain file name"),
            ));
        }
        let target = self.dir.join(name);
        if self.staged.iter().any(|(_, t)| *t == target) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{name} is staged already"),
            ));
        }
        let own = self
            .dir
            .file_name()
            .ok_or_else(|| io::Error::other("the claimed directory has no name"))?
            .to_string_lossy();
        let beside = self.dir.with_file_name(format!("{own}.{name}"));
        let (temporary, file) = create_temporary(&beside)?;
        self.staged.push((temporary, target));
        Ok(file)
    }

    /// Move every staged file into the directory and flush it and its parent.
    ///
    /// # Errors
    /// A move or a flush fails: what was moved is removed with the directory.
    pub fn publish(mut self) -> io::Result<()> {
        for (temporary, target) in &self.staged {
            rename(temporary, target)?;
        }
        sync_dir(&self.dir)?;
        match self.dir.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(parent) => sync_dir(parent)?,
            None => sync_dir(Path::new("."))?,
        }
        self.published = true;
        Ok(())
    }
}

impl Drop for NewDir {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        // Best effort: a staged file is in one of its two places.
        for (temporary, target) in &self.staged {
            let _ = std::fs::remove_file(temporary);
            let _ = std::fs::remove_file(target);
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// Identifies a Windows local fixed volume; remote/removable volumes are
/// deliberately not reported as trusted NTFS.
#[cfg(windows)]
pub fn filesystem(dir: &Path) -> io::Result<String> {
    windows::filesystem(dir)
}

/// Capture a regular configuration document under its caller's reviewed byte budget.
/// Metadata admission and a capped read both apply, including if the file grows.
/// This does not select a store, supply defaults or parse the captured content.
pub fn read_bounded(path: &Path, limit: std::num::NonZeroUsize) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    // Avoid opening known non-regular inputs (notably blocking FIFOs on Unix).
    // Recheck the opened handle too; callers retain ownership of their input path.
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other(
            "Configuration input must be a regular file",
        ));
    }
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other(
            "Configuration input must be a regular file",
        ));
    }
    let ceiling = limit.get() as u64;
    let overrun = ceiling.checked_add(1).ok_or_else(|| {
        std::io::Error::other("Configuration byte budget exceeds reader representation")
    })?;
    if metadata.len() > ceiling {
        return Err(std::io::Error::other(format!(
            "Configuration input {} exceeds its byte budget: {} bytes > {} bytes",
            path.display(),
            metadata.len(),
            ceiling
        )));
    }
    let mut bytes = Vec::new();
    file.take(overrun).read_to_end(&mut bytes)?;
    if bytes.len() > limit.get() {
        return Err(std::io::Error::other(format!(
            "Configuration input {} grew beyond its byte budget: at least {} bytes > {} bytes",
            path.display(),
            bytes.len(),
            ceiling
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
mod settled_tests {
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn a_change_within_a_tick_of_the_check_is_never_trusted_and_an_older_one_is() {
        let at = |seconds: u64, nanos: u32| UNIX_EPOCH + Duration::new(seconds, nanos);
        let now = at(1_000, 0);
        // Changed long before: settled.
        assert!(super::settled(Some(at(900, 5)), (900, 5), now));
        // Changed within the last second (whole-second file systems show nanos 0): not.
        assert!(!super::settled(Some(at(999, 0)), (999, 0), now));
        assert!(!super::settled(Some(at(999, 500)), (999, 500), now));
        // Exactly one tick old is not more than a tick.
        assert!(!super::settled(Some(at(999, 0)), (998, 0), now));
        // The later of the two times counts; a time after the check, or unreadable, is not settled.
        assert!(!super::settled(Some(at(999, 900)), (900, 0), now));
        assert!(!super::settled(Some(at(1_001, 0)), (1_001, 0), now));
        assert!(!super::settled(None, (-1, 0), now));
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn a_new_directory_is_published_whole_or_not_at_all() {
        use std::io::Write as _;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("export");
        let mut new = NewDir::claim(&dir).unwrap();
        // Claimed: a second claim is refused, never a shared directory.
        assert_eq!(
            NewDir::claim(&dir).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        for hostile in ["../escape", "a/b", "", ".", "..", "/abs"] {
            assert!(new.stage(hostile).is_err(), "{hostile:?} was staged");
        }
        let mut file = new.stage("readings.parquet").unwrap();
        assert!(new.stage("readings.parquet").is_err(), "staged twice");
        file.write_all(b"rows").unwrap();
        file.sync_all().unwrap();
        drop(file);
        // Nothing under its final name before publishing.
        assert!(!dir.join("readings.parquet").exists());
        new.publish().unwrap();
        assert_eq!(
            std::fs::read(dir.join("readings.parquet")).unwrap(),
            b"rows"
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);

        // Dropped unpublished: the directory and what was staged are gone.
        let failed = root.path().join("failed");
        let mut new = NewDir::claim(&failed).unwrap();
        new.stage("gaps.parquet").unwrap();
        drop(new);
        assert!(!failed.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_copied_descriptor_cannot_extend_a_dropped_lease() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.csv");
        let lease = FileLease::acquire(&path).unwrap();
        let copied = lease.file.try_clone().unwrap();
        assert_eq!(
            FileLease::acquire(&path).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(lease);
        let next = FileLease::acquire(&path).unwrap();
        // The stale copy must neither retain the old ownership nor release the new one.
        drop(copied);
        assert_eq!(
            FileLease::acquire(&path).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(next);
        FileLease::acquire(&path).unwrap();
    }

    #[test]
    fn a_file_rewritten_in_place_with_its_length_and_times_put_back_is_not_unchanged() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.bin");
        std::fs::write(&path, b"verified bytes").unwrap();
        let before = std::fs::metadata(&path).unwrap();
        // Unix: the file changed within a tick of now, so a rewrite in the same tick could
        // leave every stamp as it is; no evidence is given and the caller reads it again.
        let unchanged = Unchanged::take(&path, std::time::SystemTime::now()).unwrap();
        if cfg!(unix) {
            assert!(unchanged.is_none(), "a just-changed file has no evidence");
            return;
        }
        let unchanged = unchanged.unwrap();
        assert!(unchanged.holds(&path));
        match std::fs::OpenOptions::new().write(true).open(&path) {
            // Windows: the held file refuses writers; its bytes cannot change.
            Err(_) => {
                assert_eq!(std::fs::read(&path).unwrap(), b"verified bytes");
                assert!(unchanged.holds(&path));
            }
            Ok(mut file) => {
                file.write_all(b"forged!! bytes").unwrap();
                let times = std::fs::FileTimes::new().set_modified(before.modified().unwrap());
                #[cfg(windows)]
                let times = {
                    use std::os::windows::fs::FileTimesExt as _;
                    times.set_created(before.created().unwrap())
                };
                file.set_times(times).unwrap();
                drop(file);
                let after = std::fs::metadata(&path).unwrap();
                assert_eq!(after.len(), before.len());
                assert_eq!(after.modified().unwrap(), before.modified().unwrap());
                assert!(!unchanged.holds(&path));
            }
        }
    }
    /// A check time as if the file had been written long before: evidence is given for a fresh
    /// file. Only for tests whose change is caught by identity or absence, never by times.
    fn as_if_settled() -> std::time::SystemTime {
        std::time::SystemTime::now() + std::time::Duration::from_secs(5)
    }
    #[test]
    fn another_file_at_the_same_path_is_not_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.bin");
        std::fs::write(&path, b"verified bytes").unwrap();
        let unchanged = Unchanged::take(&path, as_if_settled()).unwrap().unwrap();
        let replacement = dir.path().join("replacement.bin");
        std::fs::write(&replacement, b"forged!! bytes").unwrap();
        match rename(&replacement, &path) {
            // Windows: the held file cannot be replaced.
            Err(_) => assert!(unchanged.holds(&path)),
            Ok(()) => assert!(!unchanged.holds(&path)),
        }
    }
    /// Evidence never pins its folder: the owner can still remove an installed package, and
    /// the removed file is no longer unchanged.
    #[test]
    fn a_held_file_and_its_folder_stay_removable() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("object");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("package.bin");
        std::fs::write(&path, b"verified bytes").unwrap();
        let unchanged = Unchanged::take(&path, as_if_settled()).unwrap().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!folder.exists());
        assert!(!unchanged.holds(&path));
    }
    #[cfg(unix)]
    #[test]
    fn private_permissions_restrict_existing_material_without_changing_bytes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        std::fs::create_dir(&private).unwrap();
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o777)).unwrap();
        private_directory(&private).unwrap();
        assert_eq!(
            std::fs::metadata(&private).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let key = private.join("key");
        std::fs::write(&key, b"disposable fixture").unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o666)).unwrap();
        owner_only(&key).unwrap();
        assert_eq!(
            std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read(&key).unwrap(), b"disposable fixture");
        assert!(private_directory(&key).is_err());
    }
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
    fn publication_and_permissions_work_beyond_legacy_path_limit() {
        let temp = tempfile::tempdir().unwrap();
        let mut directory = temp.path().to_owned();
        while directory.as_os_str().len() <= 260 {
            directory = directory.join("disposable-long-path");
        }
        std::fs::create_dir_all(&directory).unwrap();
        super::private_directory(&directory).unwrap();
        let from = directory.join("temporary");
        let to = directory.join("published");
        std::fs::write(&from, b"sealed fixture").unwrap();
        super::owner_only(&from).unwrap();
        super::rename(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"sealed fixture");
        assert!(!from.exists());
    }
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

mod pinned_file;
mod pinned_text;
pub use pinned_file::{Memo, PinnedFile};
pub use pinned_text::PinnedText;

/// Versioned envelope for caller-admitted text pins, not arbitrary filesystem access.
pub const TEXT_PINS_ENV: &str = "KYUBI_PACKAGE_DATA_V1";

/// Test support: run `take` (take a lock and drop it; `false` when refused) for `run` while
/// four threads start `true` all the time; how many takes, how many refused.
#[cfg(all(unix, any(test, feature = "test-support")))]
#[doc(hidden)]
pub fn lease_stress(run: std::time::Duration, mut take: impl FnMut() -> bool) -> (u64, u64) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let starters: Vec<_> = (0..4)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::process::Command::new("true").status();
                }
            })
        })
        .collect();
    let (mut taken, mut refused) = (0, 0);
    let end = std::time::Instant::now() + run;
    while std::time::Instant::now() < end {
        taken += 1;
        if !take() {
            refused += 1;
        }
    }
    stop.store(true, Ordering::Relaxed);
    for starter in starters {
        let _ = starter.join();
    }
    (taken, refused)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod lease_tests {
    use super::FileLease;
    use std::process::{Command, Stdio};

    /// A child holding a copy of the lease's open file (as one being started by another thread
    /// does until its program starts) does not keep the lease once its owner dropped it.
    #[test]
    fn a_dropped_lease_is_free_while_a_child_still_holds_a_copy_of_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.csv");
        let lease = FileLease::acquire(&path).unwrap();
        // The child is given the lock's open file as its standard input and lives on.
        let mut child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::from(lease.file.try_clone().unwrap()))
            .spawn()
            .unwrap();
        assert_eq!(
            FileLease::acquire(&path).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "held while its owner holds it"
        );
        drop(lease);
        let again = FileLease::acquire(&path);
        let _ = child.kill();
        let _ = child.wait();
        again.unwrap();
    }

    /// Stress (the repro from the review): one thread takes and drops a lease for 5 s while four
    /// threads start `true` all the time. Nobody else holds it, so no take may be refused.
    #[test]
    fn a_lease_taken_again_and_again_while_children_start_is_never_found_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.csv");
        let (taken, refused) =
            super::lease_stress(
                std::time::Duration::from_secs(5),
                || match FileLease::acquire(&path) {
                    Ok(lease) => {
                        drop(lease);
                        true
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
                    Err(e) => panic!("{e}"),
                },
            );
        eprintln!("FileLease: {taken} takes, {refused} refused");
        assert!(taken > 0);
        assert_eq!(
            refused, 0,
            "{refused} of {taken} takes refused with nobody holding it"
        );
    }
}

/// One line on standard error that never panics: `eprintln!` panics when the stream refuses the
/// write (a full disk under a service's output, hole 57); this drops the line instead.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr(), $($arg)*);
    }};
}
