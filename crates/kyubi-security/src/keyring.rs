//! A site's data keys, for encryption at rest. Records are encrypted with a data key
//! (AES-256-GCM, or ChaCha20-Poly1305 where the CPU has no AES instructions); each data key is
//! kept only wrapped by the master key (the key port). The ring file holds the wrapped data keys
//! and the master key wrapped by the recovery key, so the ring and the recovery key open the
//! data on another machine. Rotation adds a new data key; old ones stay, wrapped, for old
//! records.

use crate::keys::{KeyError, KeyProvider};
use ring::aead::{AES_256_GCM, Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;
use zeroize::Zeroizing;

/// The ring file's format version.
const FORMAT: u32 = 1;
/// A data key's bytes.
const KEY_BYTES: usize = 32;

/// How records are encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Algorithm {
    /// AES-256-GCM, where the CPU has AES instructions.
    Aes256Gcm,
    /// ChaCha20-Poly1305, fast without AES instructions (a Raspberry Pi).
    Chacha20Poly1305,
}

impl Algorithm {
    /// The code stored with each encrypted record.
    pub fn code(self) -> u8 {
        match self {
            Self::Aes256Gcm => 1,
            Self::Chacha20Poly1305 => 2,
        }
    }

    /// The algorithm of a stored code.
    pub fn of(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Aes256Gcm),
            2 => Some(Self::Chacha20Poly1305),
            _ => None,
        }
    }

    /// The faster one on this CPU.
    pub fn preferred() -> Self {
        #[cfg(target_arch = "x86_64")]
        let aes = std::arch::is_x86_feature_detected!("aes")
            && std::arch::is_x86_feature_detected!("pclmulqdq");
        #[cfg(target_arch = "aarch64")]
        let aes = std::arch::is_aarch64_feature_detected!("aes");
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        let aes = false;
        if aes {
            Self::Aes256Gcm
        } else {
            Self::Chacha20Poly1305
        }
    }

    fn aead(self) -> &'static ring::aead::Algorithm {
        match self {
            Self::Aes256Gcm => &AES_256_GCM,
            Self::Chacha20Poly1305 => &CHACHA20_POLY1305,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    /// The master key wrapped by the recovery key (hex).
    recovery: String,
    /// The data key new records use.
    current: u32,
    keys: Vec<Stored>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    id: u32,
    algorithm: Algorithm,
    created_ms: i64,
    /// Wrapped by the master key (hex).
    wrapped: String,
}

/// One record's ciphertext and how to open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    /// The data key.
    pub key: u32,
    /// The algorithm.
    pub algorithm: Algorithm,
    /// The nonce, random per record.
    pub nonce: [u8; NONCE_LEN],
    /// Ciphertext with its tag.
    pub ciphertext: Vec<u8>,
}

/// The data keys a site's records are encrypted with, opened by the master key.
pub struct KeyRing {
    keys: BTreeMap<u32, (Algorithm, i64, LessSafeKey)>,
    current: u32,
}

impl std::fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRing")
            .field("keys", &self.keys.keys().collect::<Vec<_>>())
            .field("current", &self.current)
            .finish()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, KeyError> {
    if !text.len().is_multiple_of(2) {
        return Err(KeyError::Unavailable);
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| KeyError::Unavailable))
        .collect()
}

fn random(bytes: &mut [u8]) -> Result<(), KeyError> {
    getrandom::fill(bytes).map_err(|_| KeyError::Unavailable)
}

fn read(path: &Path, limit: NonZeroUsize) -> Result<Option<File>, KeyError> {
    match kyubi_fs::read_bounded(path, limit) {
        Ok(bytes) => {
            let file: File = serde_json::from_slice(&bytes).map_err(|_| KeyError::Unavailable)?;
            if file.format != FORMAT {
                return Err(KeyError::Unavailable);
            }
            Ok(Some(file))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(KeyError::Unavailable),
    }
}

fn write(path: &Path, file: &File) -> Result<(), KeyError> {
    let bytes = serde_json::to_vec_pretty(file).map_err(|_| KeyError::Unavailable)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| KeyError::Unavailable)?;
    }
    kyubi_fs::write_atomically(path, &bytes).map_err(|_| KeyError::Unavailable)
}

fn new_key(keys: &dyn KeyProvider, id: u32, now_ms: i64) -> Result<Stored, KeyError> {
    let mut fresh = Zeroizing::new([0_u8; KEY_BYTES]);
    random(&mut *fresh)?;
    Ok(Stored {
        id,
        algorithm: Algorithm::preferred(),
        created_ms: now_ms,
        wrapped: hex(&keys.wrap(&*fresh)?),
    })
}

impl KeyRing {
    /// Open the ring at `path` with the master key; make it with its first data key when there
    /// is none.
    ///
    /// # Errors
    /// No master key (`NoMaster`), a ring this master key does not open (`WrongKey`), or the
    /// ring file cannot be read or written.
    pub fn open_or_create(
        path: &Path,
        keys: &dyn KeyProvider,
        limit: NonZeroUsize,
        now_ms: i64,
    ) -> Result<Self, KeyError> {
        let file = match read(path, limit)? {
            Some(file) => file,
            None => {
                let file = File {
                    format: FORMAT,
                    recovery: hex(&keys.recovery_copy()?),
                    current: 1,
                    keys: vec![new_key(keys, 1, now_ms)?],
                };
                write(path, &file)?;
                file
            }
        };
        Self::opened(&file, keys)
    }

    /// Open an existing ring only (a reader: never makes one).
    ///
    /// # Errors
    /// No ring at `path`, no master key, or a master key that does not open it.
    pub fn existing(
        path: &Path,
        keys: &dyn KeyProvider,
        limit: NonZeroUsize,
    ) -> Result<Self, KeyError> {
        let file = read(path, limit)?.ok_or(KeyError::NoMaster)?;
        Self::opened(&file, keys)
    }

    fn opened(file: &File, keys: &dyn KeyProvider) -> Result<Self, KeyError> {
        let mut opened = BTreeMap::new();
        for stored in &file.keys {
            let bytes = keys.unwrap(&unhex(&stored.wrapped)?)?;
            let key =
                UnboundKey::new(stored.algorithm.aead(), &bytes).map_err(|_| KeyError::WrongKey)?;
            opened.insert(
                stored.id,
                (stored.algorithm, stored.created_ms, LessSafeKey::new(key)),
            );
        }
        if !opened.contains_key(&file.current) {
            return Err(KeyError::MissingKey(file.current));
        }
        Ok(Self {
            keys: opened,
            current: file.current,
        })
    }

    /// Keep the current recovery key's copy of the master key in the ring at `path` (after a
    /// new recovery key was issued), so the newest key is the one that restores the data.
    ///
    /// # Errors
    /// No ring at `path`, no master key or recovery key, or the ring cannot be written.
    pub fn refresh_recovery(
        path: &Path,
        keys: &dyn KeyProvider,
        limit: NonZeroUsize,
    ) -> Result<(), KeyError> {
        let mut file = read(path, limit)?.ok_or(KeyError::NoMaster)?;
        Self::opened(&file, keys)?;
        file.recovery = hex(&keys.recovery_copy()?);
        write(path, &file)
    }

    /// Add a new data key and make it current; older keys stay for older records.
    ///
    /// # Errors
    /// The ring cannot be opened or written.
    pub fn rotate(
        path: &Path,
        keys: &dyn KeyProvider,
        limit: NonZeroUsize,
        now_ms: i64,
    ) -> Result<u32, KeyError> {
        let mut file = read(path, limit)?.ok_or(KeyError::NoMaster)?;
        Self::opened(&file, keys)?;
        let id = file
            .keys
            .iter()
            .map(|k| k.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(KeyError::Unavailable)?;
        file.keys.push(new_key(keys, id, now_ms)?);
        file.current = id;
        write(path, &file)?;
        Ok(id)
    }

    /// On another machine: keep the master key the ring's recovery copy holds, opened by the
    /// recovery key, so this machine reads the data.
    ///
    /// # Errors
    /// No ring, a recovery key that does not open it, or another master key here.
    pub fn restore(
        path: &Path,
        keys: &dyn KeyProvider,
        recovery_key: &str,
        limit: NonZeroUsize,
    ) -> Result<(), KeyError> {
        let file = read(path, limit)?.ok_or(KeyError::NoMaster)?;
        keys.restore(recovery_key, &unhex(&file.recovery)?)
    }

    /// The current data key's id.
    pub fn current(&self) -> u32 {
        self.current
    }

    /// The current data key's algorithm.
    pub fn algorithm(&self) -> Algorithm {
        self.keys
            .get(&self.current)
            .map_or_else(Algorithm::preferred, |(a, _, _)| *a)
    }

    /// When the current data key was made.
    pub fn current_since_ms(&self) -> i64 {
        self.keys.get(&self.current).map_or(0, |(_, at, _)| *at)
    }

    /// Encrypt `plaintext` with the current data key; `aad` binds it to where it is kept.
    ///
    /// # Errors
    /// No randomness, or the AEAD refuses (not expected).
    pub fn encrypt(&self, aad: &[u8], plaintext: &[u8]) -> Result<Sealed, KeyError> {
        let (algorithm, _, key) = self
            .keys
            .get(&self.current)
            .ok_or(KeyError::MissingKey(self.current))?;
        let mut nonce = [0_u8; NONCE_LEN];
        random(&mut nonce)?;
        let mut ciphertext = plaintext.to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(aad),
            &mut ciphertext,
        )
        .map_err(|_| KeyError::Unavailable)?;
        Ok(Sealed {
            key: self.current,
            algorithm: *algorithm,
            nonce,
            ciphertext,
        })
    }

    /// Decrypt a record `encrypt` sealed.
    ///
    /// # Errors
    /// A data key the ring lacks (`MissingKey`), or a changed ciphertext, nonce, algorithm or
    /// associated data (`WrongKey`).
    pub fn decrypt(&self, aad: &[u8], sealed: &Sealed) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        let (algorithm, _, key) = self
            .keys
            .get(&sealed.key)
            .ok_or(KeyError::MissingKey(sealed.key))?;
        if *algorithm != sealed.algorithm {
            return Err(KeyError::WrongKey);
        }
        let mut buffer = Zeroizing::new(sealed.ciphertext.clone());
        let plain = key
            .open_in_place(
                Nonce::assume_unique_for_key(sealed.nonce),
                Aad::from(aad),
                &mut buffer,
            )
            .map_err(|_| KeyError::WrongKey)?;
        Ok(Zeroizing::new(plain.to_vec()))
    }
}

#[cfg(test)]
#[path = "keyring_tests.rs"]
mod tests;

/// The `Encrypted` record kind (config/kinds.toml): a record's canonical encoding sealed by a
/// data key. The envelope is chained over this, so the log verifies without the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encrypted(pub Sealed);

impl kyubi_core::RecordKind for Encrypted {
    const NAMES: &'static [&'static str] = &["Encrypted"];
    fn encode_body(&self, enc: &mut kyubi_core::Encoder) {
        enc.u32(self.0.key)
            .u8(self.0.algorithm.code())
            .bytes(&self.0.nonce)
            .bytes(&self.0.ciphertext);
    }
    fn decode_body(
        _: &str,
        _: u32,
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, kyubi_core::DecodeError> {
        let refused = |reason: &str| {
            kyubi_core::DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: "Encrypted".into(),
                reason: reason.into(),
            })
        };
        let key = dec.u32()?;
        let algorithm = Algorithm::of(dec.u8()?).ok_or_else(|| refused("unknown algorithm"))?;
        let nonce: [u8; NONCE_LEN] = dec
            .bytes()?
            .try_into()
            .map_err(|_| refused("a nonce of the wrong length"))?;
        let ciphertext = dec.bytes()?.to_vec();
        Ok(Self(Sealed {
            key,
            algorithm,
            nonce,
            ciphertext,
        }))
    }
}

/// What a record is encrypted against: the log it is kept in. A record moved to another log
/// does not open.
pub fn associated_data(log: &kyubi_core::LogId) -> Vec<u8> {
    format!("kyubi.encrypted/1 {log}").into_bytes()
}

impl KeyRing {
    /// `record` encrypted for `log`, as an `Encrypted` record to seal.
    ///
    /// # Errors
    /// No randomness, or the record cannot be made (not expected).
    pub fn encrypt_record(
        &self,
        log: &kyubi_core::LogId,
        record: &kyubi_core::Record,
    ) -> Result<kyubi_core::Record, KeyError> {
        let sealed = self.encrypt(&associated_data(log), &record.to_bytes())?;
        kyubi_core::Record::of(&Encrypted(sealed)).map_err(|_| KeyError::Unavailable)
    }

    /// The record inside `record` when it is `Encrypted`; any other record as it is (an old,
    /// plaintext log reads as before).
    ///
    /// # Errors
    /// A data key this ring lacks, changed bytes, a record moved from another log, or an
    /// inner record that does not read back.
    pub fn decrypt_record(
        &self,
        log: &kyubi_core::LogId,
        record: &kyubi_core::Record,
    ) -> Result<kyubi_core::Record, KeyError> {
        let Some(opened) = record.open::<Encrypted>() else {
            return Ok(record.clone());
        };
        let Encrypted(sealed) = opened.map_err(|_| KeyError::WrongKey)?;
        let plain = self.decrypt(&associated_data(log), &sealed)?;
        kyubi_core::Record::from_bytes(&plain).map_err(|_| KeyError::WrongKey)
    }
}
