//! A reviewed file checked again at the moment it is used; no package or launch policy here.
use sha2::Digest;
use std::{
    io::{self, Read},
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// What a pin remembers of its own last check: that the file was read whole and had the
/// reviewed digest, with evidence it still has those bytes ([`crate::Unchanged`]: on Unix
/// length, write and change time and identity; on Windows a handle that refuses writers). A
/// start reads the file again only when that evidence fails. It belongs to the pin (and the
/// copies of it a host keeps for its restarts), so there is no process-wide state; a new pin
/// starts with nothing remembered.
#[derive(Clone, Debug, Default)]
pub struct Memo(Arc<MemoState>);

#[derive(Debug, Default)]
struct MemoState {
    verified: Mutex<Option<crate::Unchanged>>,
    reads: AtomicU64,
    /// The clock a change's age is measured with; the system clock when not given.
    clock: Option<fn() -> std::time::SystemTime>,
}

impl Memo {
    /// A memo that measures a change's age with `clock` instead of the system clock (a test
    /// shows a file as long settled without waiting for it).
    pub fn clocked(clock: fn() -> std::time::SystemTime) -> Self {
        Self(Arc::new(MemoState {
            clock: Some(clock),
            ..MemoState::default()
        }))
    }
    fn now(&self) -> std::time::SystemTime {
        self.0
            .clock
            .map_or_else(std::time::SystemTime::now, |clock| clock())
    }
}

impl PartialEq for Memo {
    /// What a pin remembers is not part of what it pins.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Memo {}
/// A caller-admitted regular file with the exact digest reviewed and a byte budget for the read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedFile {
    /// Absolute caller-admitted path.
    pub path: PathBuf,
    /// Exact SHA-256 in hex, not publisher authentication.
    pub sha256: String,
    /// Bounds the read; a file larger than this is refused.
    pub limit: NonZeroUsize,
    /// The name it was reviewed by when that is not `path` (a link such as `/usr/bin/java`):
    /// a start that names the program so starts `path`, never what the name points to now.
    pub named: Option<PathBuf>,
    /// How much is read at a time while checking: the caller's configured copy size (the
    /// package store's `copy_chunk_bytes`), never a size built in here.
    pub chunk: NonZeroUsize,
    /// This pin's own memory of its last check ([`Memo`]); `Default::default()` for a new pin.
    pub memo: Memo,
}

impl PinnedFile {
    /// Open the file and check its bytes through the opened handle, returning that handle.
    /// While it is held, Windows refuses anyone writing, renaming or deleting the file, so what
    /// was checked is what is used. Elsewhere the handle still names the checked file even if
    /// another is put at its path. Links and changed bytes are refused, without a fallback.
    pub fn open(&self) -> io::Result<std::fs::File> {
        let refused = || io::Error::new(io::ErrorKind::InvalidData, "file changed since review");
        let meta = std::fs::symlink_metadata(&self.path)?;
        if !self.path.is_absolute() || !meta.is_file() || meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pinned file must be an absolute regular file",
            ));
        }
        // Evidence about the file at the path, taken before it is opened and checked again after:
        // the handle is then the file the evidence (and the remembered answer) is about.
        let cached = self.still_verified();
        let checked_at = self.memo.now();
        let evidence = if cached {
            None
        } else {
            crate::Unchanged::take(&self.path, checked_at)?
        };
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        // The handle itself refuses a link put at the path after the check above, and never
        // blocks on a FIFO put there.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
            options.custom_flags(
                i32::try_from(flags.bits())
                    .map_err(|_| io::Error::other("open flags do not fit the platform's type"))?,
            );
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            };
            options.share_mode(FILE_SHARE_READ);
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = options.open(&self.path)?;
        let opened = file.metadata()?;
        if !opened.is_file()
            || opened.file_type().is_symlink()
            || opened.len() > self.limit.get() as u64
        {
            return Err(refused());
        }
        if cached {
            if self.verified_handle(&file) {
                return Ok(file);
            }
            // Changed between the look and the open: read it whole like a first time.
            self.forget();
            return self.open();
        }
        let checked = digest(&file, self.limit, self.chunk)?;
        self.memo.0.reads.fetch_add(1, Ordering::Relaxed);
        let mut remembered = self
            .memo
            .0
            .verified
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match checked {
            Some(digest) if digest.eq_ignore_ascii_case(&self.sha256) => {
                // No evidence (none on this platform, or the file changed within a tick of the
                // check), or the file changed while it was read: nothing is kept, so the next
                // start reads it again.
                *remembered = evidence.filter(|evidence| evidence.describes(&file));
                Ok(file)
            }
            _ => {
                *remembered = None;
                Err(refused())
            }
        }
    }

    /// How many times this pin has read its file whole: once, then again only after the file
    /// changed. What a test counts to prove a restart is not a re-read.
    pub fn reads(&self) -> u64 {
        self.memo.0.reads.load(Ordering::Relaxed)
    }

    /// Whether the opened handle is the file this pin remembers a whole read of.
    fn verified_handle(&self, file: &std::fs::File) -> bool {
        self.memo
            .0
            .verified
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|unchanged| unchanged.describes(file))
    }

    /// Whether this pin remembers a whole read of its file and the file is still that file.
    fn still_verified(&self) -> bool {
        self.memo
            .0
            .verified
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|unchanged| unchanged.holds(&self.path))
    }
    fn forget(&self) {
        *self
            .memo
            .0
            .verified
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// A pin of the file `path` names, by its real path: a reviewed runtime is often reached
    /// through a link (`/usr/bin/java`, a package manager's folder), and the link is resolved
    /// once here, so the check at every start reads the file itself and still refuses a link.
    ///
    /// # Errors
    /// The path names nothing.
    pub fn resolved(
        path: &std::path::Path,
        sha256: String,
        limit: NonZeroUsize,
        chunk: NonZeroUsize,
    ) -> io::Result<Self> {
        let real = ordinary(path.canonicalize()?);
        Ok(Self {
            named: (real.as_path() != path).then(|| path.to_owned()),
            path: real,
            sha256,
            limit,
            chunk,
            memo: Memo::default(),
        })
    }

    /// Pin a regular file as its bytes are now (what a review records), under `limit`.
    pub fn reviewed(path: PathBuf, limit: NonZeroUsize, chunk: NonZeroUsize) -> io::Result<Self> {
        let file = std::fs::File::open(&path)?;
        let sha256 = digest(&file, limit, chunk)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "file exceeds its byte budget")
        })?;
        Ok(Self {
            path,
            sha256,
            limit,
            named: None,
            chunk,
            memo: Memo::default(),
        })
    }
}

/// A resolved Windows path in its ordinary spelling (`C:\…`) when that spelling names the same
/// file: a drive path shorter than the classic limit whose names Windows would not rewrite
/// (no trailing dot or space, no device name). Programs (a JVM, an installer's runtime) are then
/// started the way they expect; anything else keeps its extended-length spelling. Elsewhere
/// the path is returned as it is.
fn ordinary(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        const DEVICES: [&str; 22] = [
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        ];
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return path;
        };
        let Prefix::VerbatimDisk(drive) = prefix.kind() else {
            return path;
        };
        let mut plain = PathBuf::from(format!("{}:\\", char::from(drive)));
        for part in parts {
            match part {
                Component::RootDir => {}
                Component::Normal(name) => {
                    let Some(text) = name.to_str() else {
                        return path;
                    };
                    let stem = text.split('.').next().unwrap_or(text).to_ascii_uppercase();
                    if text.ends_with('.')
                        || text.ends_with(' ')
                        || DEVICES.contains(&stem.as_str())
                    {
                        return path;
                    }
                    plain.push(name);
                }
                _ => return path,
            }
        }
        // The classic path limit Windows itself defines (MAX_PATH).
        if plain.as_os_str().len() >= windows_sys::Win32::Foundation::MAX_PATH as usize {
            return path;
        }
        plain
    }
    #[cfg(not(windows))]
    path
}

/// Lower-case SHA-256 of an open file's bytes, or `None` once it reads past `limit`.
fn digest(
    file: &std::fs::File,
    limit: NonZeroUsize,
    chunk: NonZeroUsize,
) -> io::Result<Option<String>> {
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0_u8; chunk.get().min(limit.get())];
    let mut total = 0_usize;
    let mut reader = file.take(limit.get() as u64 + 1);
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total += read;
        if total > limit.get() {
            return Ok(None);
        }
        hasher.update(&buffer[..read]);
    }
    Ok(Some(crate::hex::encode(&hasher.finalize())))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const CHUNK: NonZeroUsize = NonZeroUsize::new(4096).unwrap();

    /// Put bytes at path the way an installer or an attacker replaces a file: by rename.
    pub(super) fn swap(path: &std::path::Path, bytes: &[u8]) {
        let beside = path.with_extension("swap");
        std::fs::write(&beside, bytes).unwrap();
        std::fs::rename(&beside, path).unwrap();
    }

    #[test]
    fn a_checked_file_is_read_once_until_it_changes_and_a_write_into_it_is_caught_or_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let mut pinned = pin(path.clone(), b"reviewed");
        // As if the file had been written long ago (a fresh file is not trusted for a tick).
        pinned.memo =
            Memo::clocked(|| std::time::SystemTime::now() + std::time::Duration::from_secs(5));
        for _ in 0..1_000 {
            drop(pinned.open().unwrap());
        }
        assert_eq!(pinned.reads(), 1, "a thousand starts read the file once");
        // A write into the same file: Unix sees its length move and reads it again (and
        // refuses it); on Windows the kept evidence refuses the writer. (The clock above says
        // the file is long settled while it is not, so a same-length write in this tick could
        // not be told apart: that is why real evidence is never taken within a tick.)
        match std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write as _;
                file.write_all(b"replace").unwrap();
                drop(file);
                assert!(pinned.open().is_err());
                assert_eq!(pinned.reads(), 2);
            }
            Err(error) => assert!(
                windows_refuses(),
                "only Windows refuses the writer: {error}"
            ),
        }
        // Replaced by rename: read again and refused; the reviewed bytes back: read and kept.
        swap(&path, b"replaced");
        assert!(pinned.open().is_err());
        swap(&path, b"reviewed");
        drop(pinned.open().unwrap());
        drop(pinned.open().unwrap());
        assert_eq!(pinned.reads(), if cfg!(windows) { 3 } else { 4 });
    }

    std::thread_local! {
        /// What the test clock answers on this thread (a pin's clock is a plain `fn`).
        static NOW: std::cell::Cell<Option<std::time::SystemTime>> =
            const { std::cell::Cell::new(None) };
        /// A file and bytes the test clock puts at that path on its next call: the clock is
        /// asked between the look at the path and the open, so this is a swap in that gap.
        static SWAP_ON_CLOCK: std::cell::RefCell<Option<(PathBuf, Vec<u8>)>> =
            const { std::cell::RefCell::new(None) };
    }

    fn test_clock() -> std::time::SystemTime {
        if let Some((path, bytes)) = SWAP_ON_CLOCK.with(std::cell::RefCell::take) {
            swap(&path, &bytes);
        }
        NOW.with(std::cell::Cell::get)
            .unwrap_or_else(|| std::time::SystemTime::now() + std::time::Duration::from_secs(5))
    }

    #[test]
    fn a_file_changed_within_a_tick_of_its_check_is_read_again_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let mut pinned = pin(path.clone(), b"reviewed");
        pinned.memo = Memo::clocked(test_clock);
        // The check happens half a second after the file's last change: inside one tick.
        let changed = std::fs::metadata(&path).unwrap().modified().unwrap();
        NOW.with(|now| now.set(Some(changed + std::time::Duration::from_millis(500))));
        drop(pinned.open().unwrap());
        drop(pinned.open().unwrap());
        // Unix: a write in that tick could leave the evidence as it is, so nothing is kept.
        // Windows: the kept handle refuses writers, so any evidence is settled.
        assert_eq!(pinned.reads(), if cfg!(unix) { 2 } else { 1 });
        // Once the change is older than a tick, the check is kept.
        NOW.with(|now| now.set(Some(changed + std::time::Duration::from_secs(5))));
        drop(pinned.open().unwrap());
        drop(pinned.open().unwrap());
        assert_eq!(pinned.reads(), if cfg!(unix) { 3 } else { 1 });
    }

    #[test]
    fn a_file_swapped_between_the_look_and_the_open_is_read_again_and_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let mut pinned = pin(path.clone(), b"reviewed");
        pinned.memo = Memo::clocked(test_clock);
        drop(pinned.open().unwrap());
        drop(pinned.open().unwrap());
        assert_eq!(pinned.reads(), 1, "the check is remembered");
        // The look at the path still matches; then another file is put there before the open.
        SWAP_ON_CLOCK.with(|swap| swap.replace(Some((path.clone(), b"replaced".to_vec()))));
        assert_eq!(
            pinned.open().unwrap_err().kind(),
            io::ErrorKind::InvalidData,
            "the opened handle is not the remembered file"
        );
        assert_eq!(pinned.reads(), 2);
        // The reviewed bytes swapped in the same gap: read again, then kept.
        SWAP_ON_CLOCK.with(|swap| swap.replace(Some((path.clone(), b"reviewed".to_vec()))));
        drop(pinned.open().unwrap());
        assert_eq!(pinned.reads(), 3);
    }

    /// Whether this platform keeps a writer out of a checked file.
    fn windows_refuses() -> bool {
        cfg!(windows)
    }

    fn pin(path: PathBuf, bytes: &[u8]) -> PinnedFile {
        PinnedFile {
            path,
            sha256: crate::hex::encode(&sha2::Sha256::digest(bytes)),
            limit: NonZeroUsize::new(bytes.len().max(1)).unwrap(),
            named: None,
            chunk: CHUNK,
            memo: Memo::default(),
        }
    }

    #[test]
    fn checked_bytes_open_and_changed_or_swapped_bytes_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let pinned = pin(path.clone(), b"reviewed");
        drop(pinned.open().unwrap());
        // Same length, other bytes, put in place by rename (a write into it is the next test).
        swap(&path, b"replaced");
        assert_eq!(
            pinned.open().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        // Swapped by rename.
        let other = dir.path().join("other");
        std::fs::write(&other, b"reviewed but longer").unwrap();
        std::fs::rename(&other, &path).unwrap();
        assert_eq!(
            pinned.open().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        std::fs::remove_file(&path).unwrap();
        assert!(pinned.open().is_err());
        assert!(pin("relative".into(), b"x").open().is_err());
    }

    #[test]
    fn upper_case_digest_is_the_same_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let mut pinned = pin(path, b"reviewed");
        pinned.sha256 = pinned.sha256.to_ascii_uppercase();
        assert!(pinned.open().is_ok());
    }

    #[test]
    fn a_runtime_reached_through_a_link_is_pinned_by_its_real_file_and_a_link_is_still_refused() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real-runtime");
        std::fs::write(&real, b"reviewed runtime").unwrap();
        let link = dir.path().join("runtime-link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&real, &link);
        #[cfg(windows)]
        if made.is_err() {
            // This Windows account may not make links (no developer mode): the link half of
            // this test is skipped and says so; the pin of the real file is still checked.
            eprintln!("SKIPPED (link part): this Windows account cannot make links");
            std::fs::copy(&real, &link).unwrap();
        }
        let digest = pin(real.clone(), b"reviewed runtime").sha256;
        let resolved =
            PinnedFile::resolved(&link, digest.clone(), NonZeroUsize::new(64).unwrap(), CHUNK)
                .unwrap();
        resolved.open().unwrap();
        if std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
        {
            assert_eq!(
                resolved.path.canonicalize().unwrap(),
                real.canonicalize().unwrap()
            );
            let unresolved = PinnedFile {
                path: link.clone(),
                sha256: digest,
                limit: NonZeroUsize::new(64).unwrap(),
                named: None,
                chunk: CHUNK,
                memo: Memo::default(),
            };
            assert!(
                unresolved.open().is_err(),
                "a link itself is never followed"
            );
        }
        assert!(
            PinnedFile::resolved(
                &dir.path().join("none"),
                String::new(),
                NonZeroUsize::MIN,
                CHUNK
            )
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_resolved_windows_path_starts_by_its_ordinary_spelling_when_that_names_the_same_file() {
        assert_eq!(
            ordinary(PathBuf::from(r"\\?\C:\Program Files\Java\bin\java.exe")),
            PathBuf::from(r"C:\Program Files\Java\bin\java.exe")
        );
        for kept in [
            r"\\?\C:\runtime\CON\java.exe".to_owned(),
            r"\\?\C:\runtime\trailing.\java.exe".to_owned(),
            format!(r"\\?\C:\{}\java.exe", "long".repeat(80)),
            r"\\?\UNC\server\share\java.exe".to_owned(),
        ] {
            assert_eq!(
                ordinary(PathBuf::from(&kept)),
                PathBuf::from(&kept),
                "{kept}"
            );
        }
        // A real file resolves to a spelling that opens the same file.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtime.exe");
        std::fs::write(&path, b"reviewed").unwrap();
        let pinned = PinnedFile::resolved(
            &path,
            pin(path.clone(), b"reviewed").sha256,
            NonZeroUsize::new(64).unwrap(),
            CHUNK,
        )
        .unwrap();
        assert!(
            !pinned
                .path
                .as_os_str()
                .to_string_lossy()
                .starts_with(r"\\?\")
        );
        pinned.open().unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn a_held_file_cannot_be_written_or_replaced_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let held = pin(path.clone(), b"reviewed").open().unwrap();
        assert!(std::fs::OpenOptions::new().write(true).open(&path).is_err());
        let other = dir.path().join("other");
        std::fs::write(&other, b"swapped").unwrap();
        assert!(std::fs::rename(&other, &path).is_err());
        drop(held);
        std::fs::rename(&other, &path).unwrap();
    }
}
