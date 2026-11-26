//! The local secret store behind the one credential port: secrets typed in the set-up form are
//! kept here, encrypted (ChaCha20-Poly1305) with a key file only this user can read, and only
//! their reference (`<scheme>:<name>`) is kept anywhere else. A value is never returned to a
//! caller except through `CredentialProvider::resolve` for the package that needs it.
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue, reference_parts};
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use std::{
    io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const KEY_FILE: &str = "store.key";
const KEY_BYTES: usize = 32;
const SUFFIX: &str = "secret";
/// A name is the reference's part after the scheme: letters, digits and `_`, bounded.
const NAME_BYTES: usize = 128;

/// Why the store refused; never the value, the key or a provider diagnostic.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The name is not a store name.
    #[error("not a secret store name")]
    Name,
    /// The value is empty or longer than allowed.
    #[error("the secret is empty or too long")]
    Value,
    /// The store's folder or key cannot be used: nothing was kept.
    #[error("the secret store is not available: {0}")]
    Unavailable(io::ErrorKind),
}

/// Encrypted files in one private folder, one per secret, under one owner-only key.
pub struct SecretStore {
    dir: PathBuf,
    key: LessSafeKey,
    max_value: NonZeroUsize,
}

fn unavailable(e: &io::Error) -> StoreError {
    StoreError::Unavailable(e.kind())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_BYTES
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl SecretStore {
    /// Open the store in `dir`, creating the folder and its key on first use, both owner-only.
    ///
    /// # Errors
    /// The folder or key cannot be created, protected or read.
    pub fn open(dir: &Path, max_value: NonZeroUsize) -> Result<Self, StoreError> {
        Self::open_after(dir, max_value, &|| {})
    }

    /// [`Self::open`], calling `absent` when the key was not there at first (a test holds two
    /// openers there, so both have seen no key before either makes one).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn open_pausing(
        dir: &Path,
        max_value: NonZeroUsize,
        absent: &dyn Fn(),
    ) -> Result<Self, StoreError> {
        Self::open_after(dir, max_value, absent)
    }

    fn open_after(
        dir: &Path,
        max_value: NonZeroUsize,
        absent: &dyn Fn(),
    ) -> Result<Self, StoreError> {
        std::fs::create_dir_all(dir).map_err(|e| unavailable(&e))?;
        kyubi_fs::private_directory(dir).map_err(|e| unavailable(&e))?;
        let path = dir.join(KEY_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                absent();
                Self::make_key(&path)?
            }
            Err(e) => return Err(unavailable(&e)),
        };
        let key = UnboundKey::new(&CHACHA20_POLY1305, &bytes)
            .map_err(|_| StoreError::Unavailable(io::ErrorKind::InvalidData))?;
        Ok(Self {
            dir: dir.to_owned(),
            key: LessSafeKey::new(key),
            max_value,
        })
    }

    /// The store's key, made once (audit N05): under the key's lock it is read again, and only
    /// a key still not there is made and published whole (owner-only, flushed, renamed into
    /// place). A second first opener waits for the lock and reads the key the first made, so
    /// both seal with one key. A crash leaves no key or the whole key, never part of one.
    fn make_key(path: &Path) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let _made_once = kyubi_fs::FileLease::wait(path).map_err(|e| unavailable(&e))?;
        match std::fs::read(path) {
            Ok(bytes) => Ok(Zeroizing::new(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let mut fresh = Zeroizing::new(vec![0_u8; KEY_BYTES]);
                getrandom::fill(&mut fresh)
                    .map_err(|_| StoreError::Unavailable(io::ErrorKind::Other))?;
                write_private(path, &fresh).map_err(|e| unavailable(&e))?;
                Ok(fresh)
            }
            Err(e) => Err(unavailable(&e)),
        }
    }

    /// Open an existing store only; a missing folder or key is not created.
    ///
    /// # Errors
    /// The store is not there, or cannot be read.
    pub fn open_existing(dir: &Path, max_value: NonZeroUsize) -> Result<Self, StoreError> {
        if !dir.join(KEY_FILE).is_file() {
            return Err(StoreError::Unavailable(io::ErrorKind::NotFound));
        }
        Self::open(dir, max_value)
    }

    fn path(&self, name: &str) -> Result<PathBuf, StoreError> {
        if !valid_name(name) {
            return Err(StoreError::Name);
        }
        Ok(self.dir.join(format!("{name}.{SUFFIX}")))
    }

    /// Keep `value` under `name`, replacing any earlier one; written whole or not at all.
    ///
    /// # Errors
    /// A bad name or value, or the store cannot write.
    pub fn put(&self, name: &str, value: &str) -> Result<(), StoreError> {
        let path = self.path(name)?;
        if value.is_empty() || value.len() > self.max_value.get() {
            return Err(StoreError::Value);
        }
        let mut nonce = [0_u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| StoreError::Unavailable(io::ErrorKind::Other))?;
        let mut sealed = Zeroizing::new(value.as_bytes().to_vec());
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(name.as_bytes()),
                &mut *sealed,
            )
            .map_err(|_| StoreError::Unavailable(io::ErrorKind::Other))?;
        let mut file = nonce.to_vec();
        file.extend_from_slice(&sealed);
        write_private(&path, &file).map_err(|e| unavailable(&e))
    }

    /// Remove `name`; removing one that is not there is not an error.
    ///
    /// # Errors
    /// A bad name, or the store cannot remove it.
    pub fn remove(&self, name: &str) -> Result<(), StoreError> {
        match std::fs::remove_file(self.path(name)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(unavailable(&e)),
        }
    }

    /// Whether a secret is kept under `name`; never its value.
    pub fn holds(&self, name: &str) -> bool {
        self.path(name).is_ok_and(|p| p.is_file())
    }

    fn open_value(&self, name: &str) -> Result<Zeroizing<String>, CredentialError> {
        let path = self.path(name).map_err(|_| CredentialError::Reference)?;
        let file = Zeroizing::new(std::fs::read(path).map_err(|_| CredentialError::Unavailable)?);
        if file.len() < NONCE_LEN {
            return Err(CredentialError::Unavailable);
        }
        let (nonce, sealed) = file.split_at(NONCE_LEN);
        let nonce =
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| CredentialError::Unavailable)?;
        let mut sealed = Zeroizing::new(sealed.to_vec());
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(name.as_bytes()), &mut sealed)
            .map_err(|_| CredentialError::Unavailable)?;
        Ok(Zeroizing::new(
            String::from_utf8(plain.to_vec()).map_err(|_| CredentialError::Unavailable)?,
        ))
    }
}

impl CredentialProvider for SecretStore {
    fn validate(&self, reference: &str) -> Result<(), CredentialError> {
        let (_, name) = reference_parts(reference)?;
        if valid_name(name) {
            Ok(())
        } else {
            Err(CredentialError::Reference)
        }
    }

    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        self.validate(reference)?;
        let (_, name) = reference_parts(reference)?;
        let value = self.open_value(name)?;
        SecretValue::new(value.to_string(), limit)
    }
}

/// The store as the credential port sees it: opened when a reference is resolved, never created
/// by reading, so commands that only read leave the state folder as it was.
pub struct StoreProvider {
    dir: PathBuf,
    max_value: NonZeroUsize,
}

impl StoreProvider {
    /// A provider over the store in `dir`; nothing is read or created yet.
    pub fn new(dir: PathBuf, max_value: NonZeroUsize) -> Self {
        Self { dir, max_value }
    }
}

impl CredentialProvider for StoreProvider {
    fn validate(&self, reference: &str) -> Result<(), CredentialError> {
        let (_, name) = reference_parts(reference)?;
        if valid_name(name) {
            Ok(())
        } else {
            Err(CredentialError::Reference)
        }
    }

    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        SecretStore::open_existing(&self.dir, self.max_value)
            .map_err(|_| CredentialError::Unavailable)?
            .resolve(reference, limit)
    }
}

/// Write owner-only bytes beside the destination, then rename over it (the one safe-save).
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    kyubi_fs::save_private(path, bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const LIMIT: NonZeroUsize = NonZeroUsize::new(64).unwrap();

    #[test]
    fn a_secret_is_kept_encrypted_and_only_resolved_through_the_port() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::open(dir.path(), LIMIT).unwrap();
        store.put("press_1__password", "hunter2").unwrap();
        assert!(store.holds("press_1__password"));
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(
                !bytes.windows(7).any(|w| w == b"hunter2"),
                "plain text on disk"
            );
        }
        // A second store over the same folder (a restart) reads it.
        let again = SecretStore::open(dir.path(), LIMIT).unwrap();
        let value = again.resolve("kyubi:press_1__password", LIMIT).unwrap();
        assert_eq!(value.expose(), "hunter2");
        // Changed, then removed.
        again.put("press_1__password", "correct horse").unwrap();
        assert_eq!(
            again
                .resolve("kyubi:press_1__password", LIMIT)
                .unwrap()
                .expose(),
            "correct horse"
        );
        again.remove("press_1__password").unwrap();
        assert!(!again.holds("press_1__password"));
        assert!(again.resolve("kyubi:press_1__password", LIMIT).is_err());
    }

    #[test]
    fn the_provider_never_creates_the_store_and_reads_one_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("secrets");
        let provider = StoreProvider::new(folder.clone(), LIMIT);
        assert!(provider.validate("kyubi:a").is_ok());
        assert!(provider.resolve("kyubi:a", LIMIT).is_err());
        assert!(!folder.exists(), "reading created the store");
        SecretStore::open(&folder, LIMIT)
            .unwrap()
            .put("a", "b")
            .unwrap();
        assert_eq!(provider.resolve("kyubi:a", LIMIT).unwrap().expose(), "b");
    }

    #[test]
    fn hostile_names_values_and_a_moved_file_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::open(dir.path(), LIMIT).unwrap();
        for name in [
            "",
            "../key",
            "a/b",
            "a.b",
            "x y",
            &"x".repeat(NAME_BYTES + 1),
        ] {
            assert!(
                matches!(store.put(name, "v"), Err(StoreError::Name)),
                "{name}"
            );
        }
        assert!(matches!(store.put("ok", ""), Err(StoreError::Value)));
        assert!(matches!(
            store.put("ok", &"v".repeat(65)),
            Err(StoreError::Value)
        ));
        // A secret copied under another name does not open: the name is bound into the seal.
        store.put("first", "one").unwrap();
        std::fs::copy(
            dir.path().join("first.secret"),
            dir.path().join("second.secret"),
        )
        .unwrap();
        assert!(store.resolve("kyubi:second", LIMIT).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_key_and_secrets_are_readable_by_their_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::open(&dir.path().join("secrets"), LIMIT).unwrap();
        store.put("a", "b").unwrap();
        for name in [KEY_FILE, "a.secret"] {
            let mode = std::fs::metadata(dir.path().join("secrets").join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{name} {mode:o}");
        }
    }
}
