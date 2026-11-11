use kyubi_core::{AdapterError, LogId, SeqId, adapter_sink::PositionStore};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::PathBuf,
};

/// Atomic independent destination progress. Hash-bound filenames never use user paths.
pub struct FilePositions {
    directory: PathBuf,
}
impl FilePositions {
    /// Capture the composition-owned progress directory, outside the live log.
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }
    fn path(&self, destination: &str, log: &LogId) -> PathBuf {
        let mut hash = Sha256::new();
        hash.update(b"kyubi/sink-position/v1\0");
        hash.update((destination.len() as u64).to_be_bytes());
        hash.update(destination.as_bytes());
        hash.update(log.genesis().as_bytes());
        self.directory.join(format!(
            "{}.position",
            kyubi_core::Hash32::from_bytes(hash.finalize().into())
        ))
    }
}
impl PositionStore for FilePositions {
    fn load(&self, destination: &str, log: &LogId) -> Result<Option<SeqId>, AdapterError> {
        // Fixed-size, sealed position format; oversized/corrupt evidence replays from start.
        let path = self.path(destination, log);
        let mut file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take((kyubi_core::KokonoePosition::new(log, None).to_bytes().len() + 1) as u64)
            .read_to_end(&mut bytes)?;
        Ok(kyubi_core::KokonoePosition::from_bytes(&bytes, log)
            .ok()
            .and_then(|p| p.acked()))
    }
    fn save(&self, destination: &str, log: &LogId, through: SeqId) -> Result<(), AdapterError> {
        std::fs::create_dir_all(&self.directory)?;
        let position = kyubi_core::KokonoePosition::new(log, Some(through));
        let mut temporary = tempfile::NamedTempFile::new_in(&self.directory)?;
        temporary.write_all(&position.to_bytes())?;
        temporary.as_file().sync_all()?;
        kyubi_fs::rename(temporary.path(), &self.path(destination, log))?;
        kyubi_fs::sync_dir(&self.directory)?;
        Ok(())
    }
}
