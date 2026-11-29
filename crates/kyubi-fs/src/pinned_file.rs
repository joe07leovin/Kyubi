//! A reviewed file checked again at the moment it is used; no package or launch policy here.
use sha2::Digest;
use std::{
    io::{self, Read},
    num::NonZeroUsize,
    path::PathBuf,
};

/// A caller-admitted regular file with the exact digest reviewed and a byte budget for the read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedFile {
    /// Absolute caller-admitted path.
    pub path: PathBuf,
    /// Exact SHA-256 in hex, not publisher authentication.
    pub sha256: String,
    /// Bounds the read; a file larger than this is refused.
    pub limit: NonZeroUsize,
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
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
        }
        let file = options.open(&self.path)?;
        let opened = file.metadata()?;
        if !opened.is_file() || opened.len() > self.limit.get() as u64 {
            return Err(refused());
        }
        match digest(&file, self.limit)? {
            Some(digest) if digest.eq_ignore_ascii_case(&self.sha256) => Ok(file),
            _ => Err(refused()),
        }
    }

    /// Pin a regular file as its bytes are now (what a review records), under `limit`.
    pub fn reviewed(path: PathBuf, limit: NonZeroUsize) -> io::Result<Self> {
        let file = std::fs::File::open(&path)?;
        let sha256 = digest(&file, limit)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "file exceeds its byte budget")
        })?;
        Ok(Self {
            path,
            sha256,
            limit,
        })
    }
}

/// Lower-case SHA-256 of an open file's bytes, or `None` once it reads past `limit`.
fn digest(file: &std::fs::File, limit: NonZeroUsize) -> io::Result<Option<String>> {
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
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

    fn pin(path: PathBuf, bytes: &[u8]) -> PinnedFile {
        PinnedFile {
            path,
            sha256: crate::hex::encode(&sha2::Sha256::digest(bytes)),
            limit: NonZeroUsize::new(bytes.len().max(1)).unwrap(),
        }
    }

    #[test]
    fn checked_bytes_open_and_changed_or_swapped_bytes_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        std::fs::write(&path, b"reviewed").unwrap();
        let pinned = pin(path.clone(), b"reviewed");
        drop(pinned.open().unwrap());
        // Same length, other bytes.
        std::fs::write(&path, b"replaced").unwrap();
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
