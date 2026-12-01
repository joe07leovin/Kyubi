//! The document store: content-addressed (a version is the SHA-256 of the bytes, so the same
//! bytes are stored once) and encrypted at rest with the site's data keys (the
//! kyubi-security key ring, the cipher encrypted logs use). The sealed records say what a
//! version is and what it is linked to; this keeps only its bytes. Nothing here is a folder:
//! folders are views over links ([`crate::Documents::folder`]).
use kyubi_security::keyring::{Algorithm, KeyRing, Sealed};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// A stored file's first bytes, and its format.
const MAGIC: &[u8; 4] = b"KYD1";
/// Nonce bytes of the cipher.
const NONCE: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No such version is stored.
    Missing(String),
    /// The bytes were changed, moved or are under a key this ring lacks.
    Damaged(String),
    /// A new version would exceed the configured count or encrypted byte limit.
    Budget,
    Disk(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(v) => write!(f, "document version {v} is not stored"),
            Self::Damaged(v) => write!(f, "document version {v} does not open"),
            Self::Budget => f.write_str("document store quota reached"),
            Self::Disk(e) => write!(f, "document store: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// The document store in one folder of the state directory.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    versions_max: usize,
    bytes_max: u64,
}

/// What a stored version is bound to: its own digest, so a file renamed to another version
/// does not open.
fn associated(version: &str) -> Vec<u8> {
    format!("kyubi.document/1 {version}").into_bytes()
}

fn valid(version: &str) -> bool {
    version.len() == 64 && version.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Store {
    /// The store in `dir`, made when missing.
    ///
    /// # Errors
    /// The folder cannot be made.
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        let settings = crate::Settings::shipped().map_err(StoreError::Disk)?;
        Self::with_settings(dir, &settings)
    }

    /// Open a store enforcing the site's quotas on every new encrypted version.
    ///
    /// # Errors
    /// The folder or shipped quota cannot be read.
    pub fn with_settings(dir: &Path, settings: &crate::Settings) -> Result<Self, StoreError> {
        let bytes_max = match settings.store_bytes {
            Some(bytes) => bytes,
            None => crate::Settings::shipped()
                .map_err(StoreError::Disk)?
                .store_bytes
                .ok_or_else(|| StoreError::Disk("missing shipped document store quota".into()))?,
        };
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Disk(e.to_string()))?;
        Ok(Self {
            dir: dir.to_owned(),
            versions_max: settings.documents,
            bytes_max: bytes_max.get(),
        })
    }

    fn path(&self, version: &str) -> PathBuf {
        self.dir.join(format!("{version}.kyd"))
    }

    pub fn has(&self, version: &str) -> bool {
        valid(version) && self.path(version).is_file()
    }

    /// Keep `bytes` encrypted; returns its version and whether it was new (false: the same
    /// bytes were stored already, nothing written).
    ///
    /// # Errors
    /// The key ring or the disk refused.
    pub fn put(&self, ring: &KeyRing, bytes: &[u8]) -> Result<(String, bool), StoreError> {
        let version = crate::version(bytes);
        if self.has(&version) {
            return Ok((version, false));
        }
        let sealed = ring
            .encrypt(&associated(&version), bytes)
            .map_err(|e| StoreError::Disk(e.to_string()))?;
        let mut file = Vec::with_capacity(sealed.ciphertext.len() + 21);
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&sealed.key.to_le_bytes());
        file.push(sealed.algorithm.code());
        file.extend_from_slice(&sealed.nonce);
        file.extend_from_slice(&sealed.ciphertext);
        let disk = |e: std::io::Error| StoreError::Disk(e.to_string());
        let _lease = kyubi_fs::FileLease::acquire(&self.dir.join("admission")).map_err(disk)?;
        if self.has(&version) {
            return Ok((version, false));
        }
        let mut remaining = self
            .bytes_max
            .checked_sub(file.len() as u64)
            .ok_or(StoreError::Budget)?;
        let mut slots = self.versions_max.checked_sub(1).ok_or(StoreError::Budget)?;
        for entry in std::fs::read_dir(&self.dir).map_err(disk)? {
            let entry = entry.map_err(disk)?;
            let name = entry.file_name();
            if name
                .to_str()
                .and_then(|n| n.strip_suffix(".kyd"))
                .is_some_and(valid)
            {
                slots = slots.checked_sub(1).ok_or(StoreError::Budget)?;
                remaining = remaining
                    .checked_sub(entry.metadata().map_err(disk)?.len())
                    .ok_or(StoreError::Budget)?;
            }
        }
        kyubi_fs::save_private(&self.path(&version), &file).map_err(disk)?;
        Ok((version, true))
    }

    /// A version's bytes, decrypted and checked against their digest.
    ///
    /// # Errors
    /// Not stored, or changed, moved, or under a key the ring lacks.
    pub fn get(&self, ring: &KeyRing, version: &str) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let path = self.stored_path(version)?;
        let file = std::fs::read(path).map_err(|e| StoreError::Disk(e.to_string()))?;
        Self::decrypt(ring, version, &file)
    }

    /// Read at most one document's configured size plus its encrypted envelope.
    ///
    /// # Errors
    /// The encrypted file exceeds the limit, cannot be read, or fails authentication.
    pub fn get_bounded(
        &self,
        ring: &KeyRing,
        version: &str,
        plaintext_limit: usize,
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        // KYD1 header, key identifier, algorithm, nonce and 128-bit AEAD tag.
        const ENCODED_ENVELOPE_BYTES: usize = MAGIC.len() + 4 + 1 + NONCE + 16;
        let path = self.stored_path(version)?;
        let limit =
            std::num::NonZeroUsize::new(plaintext_limit.saturating_add(ENCODED_ENVELOPE_BYTES))
                .ok_or(StoreError::Budget)?;
        // A version larger than the caller's limit is a budget refusal, not a disk fault.
        let stored = std::fs::metadata(&path)
            .map_err(|e| StoreError::Disk(e.to_string()))?
            .len();
        if stored > limit.get() as u64 {
            return Err(StoreError::Budget);
        }
        let file =
            kyubi_fs::read_bounded(&path, limit).map_err(|e| StoreError::Disk(e.to_string()))?;
        Self::decrypt(ring, version, &file)
    }

    fn stored_path(&self, version: &str) -> Result<PathBuf, StoreError> {
        if !self.has(version) {
            return Err(StoreError::Missing(version.to_owned()));
        }
        Ok(self.path(version))
    }

    fn decrypt(
        ring: &KeyRing,
        version: &str,
        file: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let damaged = || StoreError::Damaged(version.to_owned());
        if file.len() < 4 + 4 + 1 + NONCE || &file[..4] != MAGIC {
            return Err(damaged());
        }
        let key = u32::from_le_bytes(file[4..8].try_into().map_err(|_| damaged())?);
        let algorithm = Algorithm::of(file[8]).ok_or_else(damaged)?;
        let nonce: [u8; NONCE] = file[9..9 + NONCE].try_into().map_err(|_| damaged())?;
        let sealed = Sealed {
            key,
            algorithm,
            nonce,
            ciphertext: file[9 + NONCE..].to_vec(),
        };
        let plain = ring
            .decrypt(&associated(version), &sealed)
            .map_err(|_| damaged())?;
        if crate::version(&plain) != version {
            return Err(damaged());
        }
        Ok(plain)
    }

    /// Every stored version, in order.
    ///
    /// # Errors
    /// The folder cannot be read.
    pub fn versions(&self) -> Result<Vec<String>, StoreError> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.dir).map_err(|e| StoreError::Disk(e.to_string()))? {
            let entry = entry.map_err(|e| StoreError::Disk(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(v) = name.strip_suffix(".kyd")
                && valid(v)
            {
                out.push(v.to_owned());
            }
        }
        out.sort();
        Ok(out)
    }
}
