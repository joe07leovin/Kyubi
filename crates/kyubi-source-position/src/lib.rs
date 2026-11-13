//! Durable read position for a source that consumes (lane rule "sources that
//! consume"). The source contract has no sealed-through acknowledgement, so a
//! package moves its position only when the host asks for the next read after
//! a batch, and replays from it after a restart: it may repeat after a crash,
//! it never skips. Positions are opaque package text, bounded, written
//! atomically (temporary file, flush, rename, directory flush).
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// Positions of one package session, inside the package's own data directory.
pub struct Positions {
    directory: PathBuf,
    limit: usize,
}

impl Positions {
    /// `directory` is the package data directory given by the host; `limit` bounds
    /// one stored position in bytes.
    pub fn new(directory: &Path, limit: usize) -> Self {
        Self {
            directory: directory.join("positions"),
            limit,
        }
    }

    /// File name bound to the stream identity by hash: no user text in paths.
    fn path(&self, stream: &str) -> PathBuf {
        let mut hash = Sha256::new();
        hash.update(b"kyubi/source-position/v1\0");
        hash.update((stream.len() as u64).to_be_bytes());
        hash.update(stream.as_bytes());
        let digest: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.directory.join(format!("{digest}.position"))
    }

    /// The stored position of `stream` (for example "source/stream/subject"),
    /// `None` when nothing was stored yet. A damaged file is an error, never
    /// a silent restart from another place.
    pub fn load(&self, stream: &str) -> std::io::Result<Option<String>> {
        let file = match std::fs::File::open(self.path(stream)) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(self.limit as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "stored position exceeds its bound",
            ));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid position"))
    }

    /// Replace the stored position of `stream` atomically and durably.
    pub fn save(&self, stream: &str, position: &str) -> std::io::Result<()> {
        if position.len() > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "position exceeds its bound",
            ));
        }
        kyubi_fs::create_dir_durable(&self.directory)?;
        let mut temporary = tempfile::NamedTempFile::new_in(&self.directory)?;
        temporary.write_all(position.as_bytes())?;
        temporary.as_file().sync_all()?;
        kyubi_fs::rename(temporary.path(), &self.path(stream))?;
        kyubi_fs::sync_dir(&self.directory)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn positions_survive_a_new_session_and_stay_bounded() {
        let directory = tempfile::tempdir().unwrap();
        let positions = Positions::new(directory.path(), 64);
        assert_eq!(positions.load("a").unwrap(), None);
        positions.save("a", "17").unwrap();
        positions.save("b", "3").unwrap();
        positions.save("a", "18").unwrap();
        let reopened = Positions::new(directory.path(), 64);
        assert_eq!(reopened.load("a").unwrap().as_deref(), Some("18"));
        assert_eq!(reopened.load("b").unwrap().as_deref(), Some("3"));
        assert!(reopened.save("a", &"9".repeat(65)).is_err());
        assert_eq!(reopened.load("a").unwrap().as_deref(), Some("18"));
    }
}
