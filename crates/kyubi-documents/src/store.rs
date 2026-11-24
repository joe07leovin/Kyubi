//! The document store: content-addressed (a version is the SHA-256 of the bytes, so the same
//! bytes are stored once) and encrypted at rest with the site's data keys (the
//! kyubi-security key ring, the cipher encrypted logs use). The sealed records say what a
//! version is and what it is linked to; this keeps only its bytes. Nothing here is a folder:
//! folders are views over links ([`crate::Documents::folder`]).
use kyubi_security::keyring::{Algorithm, KeyRing, Sealed};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// A stored file's first bytes, and its format.
const MAGIC: &[u8; 4] = b"KYD1";
/// Nonce bytes of the cipher.
const NONCE: usize = 12;
/// Immutable KYD1 framing: magic, key id, algorithm, nonce and AEAD tag.
const ENCODED_HEADER_BYTES: usize =
    MAGIC.len() + std::mem::size_of::<u32>() + std::mem::size_of::<u8>() + NONCE;
const ENCODED_TAG_BYTES: usize = 16;
const ENCODED_OVERHEAD_BYTES: usize = ENCODED_HEADER_BYTES + ENCODED_TAG_BYTES;

/// Why the store refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No such version is stored.
    Missing(String),
    /// The bytes were changed, moved or are under a key this ring lacks.
    Damaged(String),
    /// The disk refused.
    Disk(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(v) => write!(f, "document version {v} is not stored"),
            Self::Damaged(v) => write!(f, "document version {v} does not open"),
            Self::Disk(e) => write!(f, "document store: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// The document store in one folder of the state directory.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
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
        kyubi_fs::create_dir_durable(dir).map_err(|e| StoreError::Disk(e.to_string()))?;
        kyubi_fs::private_directory(dir).map_err(|e| StoreError::Disk(e.to_string()))?;
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    fn path(&self, version: &str) -> PathBuf {
        self.dir.join(format!("{version}.kyd"))
    }

    /// Whether this version's bytes are stored.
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
            // Presence alone is not recoverability: never acknowledge damaged existing bytes.
            self.get_bounded(
                ring,
                &version,
                NonZeroUsize::new(bytes.len()).unwrap_or(NonZeroUsize::MIN),
            )?;
            return Ok((version, false));
        }
        let sealed = ring
            .encrypt(&associated(&version), bytes)
            .map_err(|e| StoreError::Disk(e.to_string()))?;
        let mut file = Vec::with_capacity(sealed.ciphertext.len() + ENCODED_HEADER_BYTES);
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&sealed.key.to_le_bytes());
        file.push(sealed.algorithm.code());
        file.extend_from_slice(&sealed.nonce);
        file.extend_from_slice(&sealed.ciphertext);
        let disk = |e: std::io::Error| StoreError::Disk(e.to_string());
        kyubi_fs::save_private(&self.path(&version), &file).map_err(disk)?;
        Ok((version, true))
    }

    /// A version's bytes, decrypted and checked against their digest.
    ///
    /// # Errors
    /// Not stored, or changed, moved, or under a key the ring lacks.
    pub fn get(&self, ring: &KeyRing, version: &str) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        if !self.has(version) {
            return Err(StoreError::Missing(version.to_owned()));
        }
        let file =
            std::fs::read(self.path(version)).map_err(|e| StoreError::Disk(e.to_string()))?;
        Self::open_bytes(ring, version, &file)
    }

    /// Open a version within the caller's plaintext byte budget, including the fixed
    /// encrypted-frame overhead in the disk read bound.
    ///
    /// # Errors
    /// Missing, oversized, damaged or unavailable encrypted content. Nothing is replaced.
    pub fn get_bounded(
        &self,
        ring: &KeyRing,
        version: &str,
        limit: NonZeroUsize,
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        if !self.has(version) {
            return Err(StoreError::Missing(version.to_owned()));
        }
        let disk_limit = limit
            .checked_add(ENCODED_OVERHEAD_BYTES)
            .ok_or_else(|| StoreError::Disk("document byte budget overflow".into()))?;
        let file = kyubi_fs::read_bounded(&self.path(version), disk_limit)
            .map_err(|e| StoreError::Disk(e.to_string()))?;
        let plain = Self::open_bytes(ring, version, &file)?;
        if plain.len() > limit.get() {
            return Err(StoreError::Disk("document exceeds its byte budget".into()));
        }
        Ok(plain)
    }

    fn open_bytes(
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
