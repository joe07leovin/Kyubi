//! A reviewed file checked again at the moment it is used; no package or launch policy here.
use sha2::Digest;
use std::{
    collections::BTreeMap,
    io::{self, Read},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// A file this process read whole and found with its reviewed digest, and evidence that it
/// still has those bytes ([`crate::Unchanged`]: on Unix length, write and change time and
/// identity; on Windows a handle that refuses writers). A start reads a file again only when
/// that evidence no longer holds. One entry per pinned path, so it is bounded by the files
/// pinned (a package store's inventory), not by the number of starts.
struct Verified {
    sha256: String,
    unchanged: crate::Unchanged,
}

static VERIFIED: Mutex<BTreeMap<PathBuf, Verified>> = Mutex::new(BTreeMap::new());
/// Whole reads per pinned path (bounded like [`VERIFIED`]).
static READS: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

/// How many times this process has read `path` whole to check it: once, then again only after
/// the file changed. What a test counts to prove a restart is not a re-read.
pub fn reads(path: &Path) -> u64 {
    READS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(path)
        .copied()
        .unwrap_or(0)
}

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
        // the handle is then the file the evidence (and the cached answer) is about.
        let cached = {
            let held = VERIFIED.lock().unwrap_or_else(PoisonError::into_inner);
            held.get(&self.path).is_some_and(|verified| {
                verified.sha256.eq_ignore_ascii_case(&self.sha256)
                    && verified.unchanged.holds(&self.path)
            })
        };
        let evidence = if cached {
            None
        } else {
            crate::Unchanged::take(&self.path)?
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
            let still = VERIFIED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&self.path)
                .is_some_and(|verified| verified.unchanged.holds(&self.path));
            if still {
                return Ok(file);
            }
            // Changed between the look and the open: read it whole like a first time.
            return self.open();
        }
        let checked = digest(&file, self.limit, self.chunk)?;
        *READS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(self.path.clone())
            .or_default() += 1;
        let mut held = VERIFIED.lock().unwrap_or_else(PoisonError::into_inner);
        match checked {
            Some(digest) if digest.eq_ignore_ascii_case(&self.sha256) => {
                match evidence.filter(|evidence| evidence.holds(&self.path)) {
                    Some(unchanged) => {
                        held.insert(
                            self.path.clone(),
                            Verified {
                                sha256: digest,
                                unchanged,
                            },
                        );
                    }
                    // No evidence, or the file changed while it was read: nothing is kept, so
                    // the next start reads it again.
                    None => {
                        held.remove(&self.path);
                    }
                }
                Ok(file)
            }
            _ => {
                held.remove(&self.path);
                Err(refused())
            }
        }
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

    /// Put ytes at path the way an installer or an attacker replaces a file: by rename.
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
        let pinned = pin(path.clone(), b"reviewed");
        for _ in 0..1_000 {
            drop(pinned.open().unwrap());
        }
        assert_eq!(reads(&path), 1, "a thousand starts read the file once");
        // A write into the same file: Unix sees its change time move and reads it again (and
        // refuses it); on Windows the kept evidence refuses the writer.
        match std::fs::OpenOptions::new().write(true).open(&path) {
            Ok(mut file) => {
                use std::io::Write as _;
                file.write_all(b"replaced").unwrap();
                drop(file);
                assert!(pinned.open().is_err());
                assert_eq!(reads(&path), 2);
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
        assert_eq!(reads(&path), if cfg!(windows) { 3 } else { 4 });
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
