//! The document store: content-addressed (a version is the SHA-256 of the bytes, so the same
//! bytes are stored once) and encrypted at rest with the site's data keys (the
//! kyubi-security key ring, the cipher encrypted logs use). The sealed records say what a
//! version is and what it is linked to; this keeps only its bytes. Nothing here is a folder:
//! folders are views over links ([`crate::Documents::folder`]).
use kyubi_security::keyring::{Algorithm, KeyRing, Sealed};
use std::num::{NonZeroU64, NonZeroUsize};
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
    /// Another local publisher owns the store; retry without acknowledging this attempt.
    Busy,
    /// Keeping another version would exceed the captured storage policy.
    Budget,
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
            Self::Busy => f.write_str("document store publication is busy"),
            Self::Budget => f.write_str("document store storage budget reached"),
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

/// Captured limits for all application-owned encrypted versions, not just a read-side cache.
#[derive(Debug, Clone, Copy)]
pub struct StorageBudget {
    /// Most persisted versions/unfinished publication files admitted.
    pub versions: NonZeroUsize,
    /// Most logical file bytes persisted, including encrypted framing and unfinished files.
    pub bytes: NonZeroU64,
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
        self.publish(ring, bytes, None)
    }

    /// Publish under the caller's captured storage policy. Existing, verified versions remain
    /// readable/retryable when a later policy is smaller; accepted evidence is never pruned.
    ///
    /// # Errors
    /// Busy publication, exhausted storage, unavailable keys, damaged content or a disk fault.
    pub fn put_with_budget(
        &self,
        ring: &KeyRing,
        bytes: &[u8],
        budget: StorageBudget,
    ) -> Result<(String, bool), StoreError> {
        self.publish(ring, bytes, Some(budget))
    }

    fn publish(
        &self,
        ring: &KeyRing,
        bytes: &[u8],
        budget: Option<StorageBudget>,
    ) -> Result<(String, bool), StoreError> {
        // One local publisher owns both the quota decision and immutable publication.
        // Recheck after acquiring: concurrent equal-version retries adopt the durable winner.
        let _lease = kyubi_fs::FileLease::acquire(&self.dir.join("publication")).map_err(
            |error| match error.kind() {
                std::io::ErrorKind::WouldBlock => StoreError::Busy,
                _ => StoreError::Disk(error.to_string()),
            },
        )?;
        let version = crate::version(bytes);
        let present = match std::fs::symlink_metadata(self.path(&version)) {
            Ok(metadata) if metadata.file_type().is_file() => true,
            Ok(_) => return Err(StoreError::Damaged(version)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(StoreError::Disk(error.to_string())),
        };
        if present {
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
        if let Some(budget) = budget {
            self.admit(file.len(), budget)?;
        }
        let disk = |e: std::io::Error| StoreError::Disk(e.to_string());
        kyubi_fs::save_private(&self.path(&version), &file).map_err(disk)?;
        Ok((version, true))
    }

    /// Count in place, without materializing the directory. Unfinished or unknown files consume
    /// storage too; links/directories refuse rather than escaping ownership or hiding growth.
    fn admit(&self, added: usize, budget: StorageBudget) -> Result<(), StoreError> {
        let disk = |error: std::io::Error| StoreError::Disk(error.to_string());
        let mut versions = 0usize;
        let mut bytes = u64::try_from(added).map_err(|_| StoreError::Budget)?;
        for entry in std::fs::read_dir(&self.dir).map_err(disk)? {
            let entry = entry.map_err(disk)?;
            if entry.file_name() == "publication.lock" {
                continue;
            }
            let metadata = std::fs::symlink_metadata(entry.path()).map_err(disk)?;
            if !metadata.file_type().is_file() {
                return Err(StoreError::Disk("unowned entry in document storage".into()));
            }
            versions = versions.checked_add(1).ok_or(StoreError::Budget)?;
            bytes = bytes
                .checked_add(metadata.len())
                .ok_or(StoreError::Budget)?;
            if versions >= budget.versions.get() || bytes > budget.bytes.get() {
                return Err(StoreError::Budget);
            }
        }
        if bytes > budget.bytes.get() {
            return Err(StoreError::Budget);
        }
        Ok(())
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
