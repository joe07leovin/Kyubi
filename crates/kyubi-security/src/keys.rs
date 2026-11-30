//! The key port: the master key that encryption at rest will use, and the recovery key that
//! opens it on another box. A provider creates the master key once and wraps it under each new
//! recovery key; the recovery key is given to the person once and never kept.
//!
//! The shipped provider keeps both the master key and its wrapping in the local secret store
//! (encrypted under the store's owner-only key): the master key as random bytes, the wrapping as
//! ChaCha20-Poly1305 under a key derived from the recovery key (PBKDF2-HMAC-SHA256).

use crate::secret_store::SecretStore;
use kyubi_credentials::CredentialProvider as _;
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use std::num::{NonZeroU32, NonZeroUsize};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

/// The store's name for the master key.
const MASTER: &str = "kyubi_master_key";
/// The store's name for the master key wrapped under the recovery key.
const WRAPPED: &str = "kyubi_recovery_wrap";
const KEY_BYTES: usize = 32;
const SALT_BYTES: usize = 16;
/// Crockford base32: no I, L, O or U, so a printed key reads back without doubt.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 20 characters of 5 bits: 100 bits.
const RECOVERY_CHARS: usize = 20;
/// PBKDF2 rounds for the recovery key's wrapping key.
const ROUNDS: u32 = 210_000;

/// Why the key port refused; never a key.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    /// The store could not be read or written.
    #[error("the key store is not available")]
    Unavailable,
    /// No master key has been made yet.
    #[error("no master key yet")]
    NoMaster,
    /// Not shaped like a recovery key.
    #[error("not a recovery key")]
    Shape,
    /// The key does not open it: a wrong recovery key, another site's master key, or bytes
    /// that were changed.
    #[error("this key does not open it")]
    WrongKey,
    /// A record names a data key this site's key ring does not hold.
    #[error("data key {0} is not in this site's key ring")]
    MissingKey(u32),
}

/// A recovery key, given to the person once: 20 characters in groups of four.
pub struct RecoveryKey(Zeroizing<String>);

impl RecoveryKey {
    /// The same key again, for the first run to hand out until it finishes (zeroized on drop).
    pub(crate) fn again(&self) -> Self {
        Self(Zeroizing::new(self.0.as_str().to_owned()))
    }

    /// As printed: `K7QF-2M9X-VR4D-8HTL-PW3C`.
    pub fn grouped(&self) -> String {
        self.0
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join("-")
    }
}

impl std::fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKey(..)")
    }
}

/// The key port.
pub trait KeyProvider: Send + Sync {
    /// Make the master key if there is none, then a new recovery key wrapping it (an earlier
    /// recovery key stops opening it). The key is returned once and not kept.
    ///
    /// # Errors
    /// The store is not available.
    fn issue_recovery(&self) -> Result<RecoveryKey, KeyError>;
    /// Whether `key` (grouped or not, any case) opens the master key.
    ///
    /// # Errors
    /// No master key, a key of the wrong shape, or the store is not available.
    fn check_recovery(&self, key: &str) -> Result<bool, KeyError>;
    /// `data_key` sealed under the master key, to keep beside the data.
    ///
    /// # Errors
    /// No master key, or the store is not available.
    fn wrap(&self, data_key: &[u8]) -> Result<Vec<u8>, KeyError>;
    /// A data key `wrap` sealed, opened with the master key.
    ///
    /// # Errors
    /// No master key, another master key or changed bytes (`WrongKey`).
    fn unwrap(&self, wrapped: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyError>;
    /// The master key sealed under the current recovery key, to travel with the data.
    ///
    /// # Errors
    /// No recovery key issued yet, or the store is not available.
    fn recovery_copy(&self) -> Result<Vec<u8>, KeyError>;
    /// On another machine: open `copy` (from `recovery_copy`) with the recovery key and keep
    /// the master key here. Refused when this machine already holds another master key.
    ///
    /// # Errors
    /// A key of the wrong shape, a recovery key that does not open it (`WrongKey`), or another
    /// master key here.
    fn restore(&self, key: &str, copy: &[u8]) -> Result<(), KeyError>;
}

/// Associated data of a data key sealed under the master key.
const DATA_KEY: &str = "kyubi_data_key";

/// The shipped provider: the local secret store.
pub struct StoreKeys {
    dir: std::path::PathBuf,
    rounds: NonZeroU32,
}

impl StoreKeys {
    /// The provider over the secret store in `dir`.
    pub fn new(dir: std::path::PathBuf) -> Self {
        Self {
            dir,
            rounds: NonZeroU32::MIN.saturating_add(ROUNDS - 1),
        }
    }

    /// The same with fewer rounds, for tests.
    #[doc(hidden)]
    pub fn with_rounds(dir: std::path::PathBuf, rounds: NonZeroU32) -> Self {
        Self { dir, rounds }
    }

    fn store(&self) -> Result<SecretStore, KeyError> {
        SecretStore::open(&self.dir, NonZeroUsize::MIN.saturating_add(4095))
            .map_err(|_| KeyError::Unavailable)
    }

    fn read(store: &SecretStore, name: &str) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        let value = store
            .resolve(
                &format!("kyubi:{name}"),
                NonZeroUsize::MIN.saturating_add(4095),
            )
            .map_err(|_| KeyError::NoMaster)?;
        kyubi_fs::hex::decode(value.expose())
            .map(Zeroizing::new)
            .ok_or(KeyError::Unavailable)
    }

    fn wrapping_key(&self, recovery: &[u8], salt: &[u8]) -> Result<LessSafeKey, KeyError> {
        let mut derived = Zeroizing::new([0_u8; KEY_BYTES]);
        ring::pbkdf2::derive(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            self.rounds,
            salt,
            recovery,
            &mut *derived,
        );
        let key =
            UnboundKey::new(&CHACHA20_POLY1305, &*derived).map_err(|_| KeyError::Unavailable)?;
        Ok(LessSafeKey::new(key))
    }
}

fn random(bytes: &mut [u8]) -> Result<(), KeyError> {
    getrandom::fill(bytes).map_err(|_| KeyError::Unavailable)
}

/// A typed recovery key as its 20 characters: groups, spaces and case do not matter.
fn normal(key: &str) -> Result<Zeroizing<String>, KeyError> {
    let plain: Zeroizing<String> = Zeroizing::new(
        key.chars()
            .filter(|c| !matches!(c, '-' | ' '))
            .map(|c| c.to_ascii_uppercase())
            .collect(),
    );
    if plain.len() != RECOVERY_CHARS || !plain.bytes().all(|b| ALPHABET.contains(&b)) {
        return Err(KeyError::Shape);
    }
    Ok(plain)
}

/// The approval recovery key (hole 63): an Ed25519 key derived from the site's recovery key with
/// `salt` and `rounds` (both kept in the signed approval policy), so only its public half is ever
/// stored. Typing the recovery key again, grouped or not, gives the same key.
///
/// # Errors
/// A key of the wrong shape, or no key could be made from the derived seed.
pub fn recovery_signing_key(
    key: &str,
    salt: &[u8],
    rounds: NonZeroU32,
) -> Result<ring::signature::Ed25519KeyPair, KeyError> {
    let plain = normal(key)?;
    let mut domain = b"kyubi-approval-recovery\0".to_vec();
    domain.extend_from_slice(salt);
    let mut seed = Zeroizing::new([0_u8; KEY_BYTES]);
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        rounds,
        &domain,
        plain.as_bytes(),
        &mut *seed,
    );
    ring::signature::Ed25519KeyPair::from_seed_unchecked(&*seed).map_err(|_| KeyError::Shape)
}

impl KeyProvider for StoreKeys {
    fn issue_recovery(&self) -> Result<RecoveryKey, KeyError> {
        let store = self.store()?;
        let master = match Self::read(&store, MASTER) {
            Ok(master) => master,
            Err(KeyError::NoMaster) => {
                let mut fresh = Zeroizing::new(vec![0_u8; KEY_BYTES]);
                random(&mut fresh)?;
                store
                    .put(MASTER, &kyubi_fs::hex::encode(&fresh))
                    .map_err(|_| KeyError::Unavailable)?;
                fresh
            }
            Err(e) => return Err(e),
        };
        let mut draw = Zeroizing::new([0_u8; RECOVERY_CHARS]);
        random(&mut *draw)?;
        let key: Zeroizing<String> = Zeroizing::new(
            draw.iter()
                .map(|b| char::from(ALPHABET[usize::from(b & 31)]))
                .collect(),
        );
        let mut salt = [0_u8; SALT_BYTES];
        random(&mut salt)?;
        let mut nonce = [0_u8; NONCE_LEN];
        random(&mut nonce)?;
        let mut sealed = Zeroizing::new(master.to_vec());
        self.wrapping_key(key.as_bytes(), &salt)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(WRAPPED.as_bytes()),
                &mut *sealed,
            )
            .map_err(|_| KeyError::Unavailable)?;
        let mut wrapped = salt.to_vec();
        wrapped.extend_from_slice(&nonce);
        wrapped.extend_from_slice(&sealed);
        store
            .put(WRAPPED, &kyubi_fs::hex::encode(&wrapped))
            .map_err(|_| KeyError::Unavailable)?;
        Ok(RecoveryKey(key))
    }

    fn wrap(&self, data_key: &[u8]) -> Result<Vec<u8>, KeyError> {
        let master = Self::read(&self.store()?, MASTER)?;
        let key = LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, &master).map_err(|_| KeyError::Unavailable)?,
        );
        let mut nonce = [0_u8; NONCE_LEN];
        random(&mut nonce)?;
        let mut sealed = data_key.to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(DATA_KEY.as_bytes()),
            &mut sealed,
        )
        .map_err(|_| KeyError::Unavailable)?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    fn unwrap(&self, wrapped: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        let master = Self::read(&self.store()?, MASTER)?;
        let key = LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, &master).map_err(|_| KeyError::Unavailable)?,
        );
        if wrapped.len() < NONCE_LEN {
            return Err(KeyError::WrongKey);
        }
        let (nonce, sealed) = wrapped.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| KeyError::WrongKey)?;
        let mut sealed = Zeroizing::new(sealed.to_vec());
        let opened = key
            .open_in_place(nonce, Aad::from(DATA_KEY.as_bytes()), &mut sealed)
            .map_err(|_| KeyError::WrongKey)?;
        Ok(Zeroizing::new(opened.to_vec()))
    }

    fn recovery_copy(&self) -> Result<Vec<u8>, KeyError> {
        Ok(Self::read(&self.store()?, WRAPPED)?.to_vec())
    }

    fn restore(&self, key: &str, copy: &[u8]) -> Result<(), KeyError> {
        let key = normal(key)?;
        if copy.len() < SALT_BYTES + NONCE_LEN {
            return Err(KeyError::WrongKey);
        }
        let (salt, rest) = copy.split_at(SALT_BYTES);
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| KeyError::WrongKey)?;
        let mut sealed = Zeroizing::new(sealed.to_vec());
        let master = self
            .wrapping_key(key.as_bytes(), salt)?
            .open_in_place(nonce, Aad::from(WRAPPED.as_bytes()), &mut sealed)
            .map_err(|_| KeyError::WrongKey)?;
        let store = self.store()?;
        match Self::read(&store, MASTER) {
            Ok(held) if bool::from(held.ct_eq(master)) => Ok(()),
            Ok(_) => Err(KeyError::WrongKey),
            Err(KeyError::NoMaster) => store
                .put(MASTER, &kyubi_fs::hex::encode(master))
                .and_then(|()| store.put(WRAPPED, &kyubi_fs::hex::encode(copy)))
                .map_err(|_| KeyError::Unavailable),
            Err(e) => Err(e),
        }
    }

    fn check_recovery(&self, key: &str) -> Result<bool, KeyError> {
        let key = normal(key)?;
        let store = self.store()?;
        let master = Self::read(&store, MASTER)?;
        let wrapped = Self::read(&store, WRAPPED)?;
        if wrapped.len() < SALT_BYTES + NONCE_LEN {
            return Err(KeyError::Unavailable);
        }
        let (salt, rest) = wrapped.split_at(SALT_BYTES);
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| KeyError::Unavailable)?;
        let mut sealed = Zeroizing::new(sealed.to_vec());
        let opened = match self.wrapping_key(key.as_bytes(), salt)?.open_in_place(
            nonce,
            Aad::from(WRAPPED.as_bytes()),
            &mut sealed,
        ) {
            Ok(opened) => opened,
            Err(_) => return Ok(false),
        };
        Ok(bool::from(opened.ct_eq(&master[..])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> (tempfile::TempDir, StoreKeys) {
        let dir = tempfile::tempdir().unwrap();
        let keys = StoreKeys::with_rounds(dir.path().join("store"), NonZeroU32::MIN);
        (dir, keys)
    }

    #[test]
    fn a_recovery_key_opens_the_master_key_and_a_new_one_replaces_it() {
        let (_dir, keys) = keys();
        assert!(matches!(
            keys.check_recovery("0000-0000-0000-0000-0000"),
            Err(KeyError::NoMaster)
        ));
        let first = keys.issue_recovery().unwrap();
        let grouped = first.grouped();
        assert_eq!(grouped.len(), 24);
        assert_eq!(grouped.matches('-').count(), 4);
        assert!(keys.check_recovery(&grouped).unwrap());
        assert!(
            keys.check_recovery(&grouped.to_lowercase().replace('-', " "))
                .unwrap()
        );
        let second = keys.issue_recovery().unwrap();
        assert!(keys.check_recovery(&second.grouped()).unwrap());
        assert!(
            !keys.check_recovery(&grouped).unwrap(),
            "the replaced key still opens it"
        );
    }

    #[test]
    fn the_master_key_is_made_once_and_kept() {
        let (dir, keys) = keys();
        keys.issue_recovery().unwrap();
        let store = SecretStore::open(
            &dir.path().join("store"),
            NonZeroUsize::MIN.saturating_add(4095),
        )
        .unwrap();
        let before = StoreKeys::read(&store, MASTER).unwrap();
        keys.issue_recovery().unwrap();
        assert_eq!(*StoreKeys::read(&store, MASTER).unwrap(), *before);
        // Nothing in the store holds the recovery key itself.
        let key = keys.issue_recovery().unwrap();
        for entry in std::fs::read_dir(dir.path().join("store")).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains(&key.grouped().replace('-', "")));
        }
    }

    #[test]
    fn a_key_of_the_wrong_shape_is_refused_and_never_shown() {
        let (_dir, keys) = keys();
        keys.issue_recovery().unwrap();
        for bad in [
            "",
            "short",
            "IIII-LLLL-OOOO-UUUU-0000",
            &"A".repeat(10_000),
            "K7QF-2M9X-VR4D-8HTL-PW3\u{0}",
        ] {
            assert!(
                matches!(keys.check_recovery(bad), Err(KeyError::Shape)),
                "{bad:?}"
            );
        }
        assert_eq!(
            format!("{:?}", keys.issue_recovery().unwrap()),
            "RecoveryKey(..)"
        );
    }
}
