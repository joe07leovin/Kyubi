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

/// A cipher key has one fixed format size. Never read unbounded or interpret partial bytes.
fn read_key(path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular key file",
        ));
    }
    let bound =
        NonZeroUsize::new(KEY_BYTES).ok_or_else(|| io::Error::other("invalid cipher key size"))?;
    let bytes = Zeroizing::new(kyubi_fs::read_bounded(path, bound)?);
    if bytes.len() != KEY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete cipher key",
        ));
    }
    Ok(bytes)
}

/// Initialization is a compare-and-publish under the shared local file lease, not a
/// read-then-replace race. A busy initializer refuses promptly; callers may reopen later.
fn initialize_key(path: &Path) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let _lease = kyubi_fs::FileLease::acquire(path).map_err(|error| unavailable(&error))?;
    // The winner may have published between the caller's read and this lease acquisition.
    match read_key(path) {
        Ok(bytes) => return Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(unavailable(&error)),
    }
    let dir = path
        .parent()
        .ok_or(StoreError::Unavailable(io::ErrorKind::InvalidInput))?;
    for entry in std::fs::read_dir(dir).map_err(|error| unavailable(&error))? {
        let entry = entry.map_err(|error| unavailable(&error))?;
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == SUFFIX)
        {
            // Missing authority in a populated store is recovery, never first use.
            return Err(StoreError::Unavailable(io::ErrorKind::InvalidData));
        }
    }
    let mut fresh = Zeroizing::new(vec![0_u8; KEY_BYTES]);
    getrandom::fill(&mut fresh).map_err(|_| StoreError::Unavailable(io::ErrorKind::Other))?;
    write_private(path, &fresh).map_err(|error| unavailable(&error))?;
    read_key(path).map_err(|error| unavailable(&error))
}

impl SecretStore {
    /// Open the store in `dir`, creating the folder and its key on first use, both owner-only.
    ///
    /// # Errors
    /// The folder or key cannot be created, protected or read.
    pub fn open(dir: &Path, max_value: NonZeroUsize) -> Result<Self, StoreError> {
        kyubi_fs::create_dir_durable(dir).map_err(|e| unavailable(&e))?;
        kyubi_fs::private_directory(dir).map_err(|e| unavailable(&e))?;
        let path = dir.join(KEY_FILE);
        let bytes = match read_key(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => initialize_key(&path)?,
            Err(error) => return Err(unavailable(&error)),
        };
        Self::from_key(dir, max_value, &bytes)
    }

    fn from_key(dir: &Path, max_value: NonZeroUsize, bytes: &[u8]) -> Result<Self, StoreError> {
        let key = UnboundKey::new(&CHACHA20_POLY1305, bytes)
            .map_err(|_| StoreError::Unavailable(io::ErrorKind::InvalidData))?;
        Ok(Self {
            dir: dir.to_owned(),
            key: LessSafeKey::new(key),
            max_value,
        })
    }

    /// Open an existing store only; a missing folder or key is not created.
    ///
    /// # Errors
    /// The store is not there, or cannot be read.
    pub fn open_existing(dir: &Path, max_value: NonZeroUsize) -> Result<Self, StoreError> {
        let bytes = read_key(&dir.join(KEY_FILE)).map_err(|error| unavailable(&error))?;
        Self::from_key(dir, max_value, &bytes)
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
    use std::io::{BufRead as _, Write as _};

    const LIMIT: NonZeroUsize = NonZeroUsize::new(64).unwrap();

    // Process fixtures are deliberately dormant in an ordinary test invocation.
    #[test]
    fn initialization_process_fixture() {
        let Some(dir) = std::env::var_os("KYUBI_SECRET_STORE_FIXTURE") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let name = std::env::var("KYUBI_SECRET_STORE_FIXTURE_NAME").unwrap();
        if name == "crash" {
            let path = dir.join(KEY_FILE);
            let _lease = kyubi_fs::FileLease::acquire(&path).unwrap();
            let (temporary, mut file) = kyubi_fs::create_temporary(&path).unwrap();
            kyubi_fs::owner_only(&temporary).unwrap();
            file.write_all(b"cut").unwrap();
            file.sync_all().unwrap();
            println!("READY");
            std::io::stdout().flush().unwrap();
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
            panic!("crash fixture must be killed while it owns initialization");
        }
        // Both processes observe missing authority, but must obey the parent's held lease.
        assert_eq!(
            read_key(&dir.join(KEY_FILE)).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(matches!(
            SecretStore::open(&dir, LIMIT),
            Err(StoreError::Unavailable(io::ErrorKind::WouldBlock))
        ));
        println!("READY");
        std::io::stdout().flush().unwrap();
        let mut line = String::new();
        assert_ne!(std::io::stdin().read_line(&mut line).unwrap(), 0);
        // Resume the initializer from the already-observed absence. Do not go through
        // open's fast path again: the second process must exercise the recheck UNDER
        // the lease after the first has published, or a missing recheck could go unnoticed.
        let bytes = initialize_key(&dir.join(KEY_FILE)).unwrap();
        let store = SecretStore::from_key(&dir, LIMIT, &bytes).unwrap();
        store.put(&name, &format!("fixture-{name}")).unwrap();
    }

    fn process_fixture(dir: &Path, name: &str) -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "secret_store::tests::initialization_process_fixture",
                "--nocapture",
            ])
            .env("KYUBI_SECRET_STORE_FIXTURE", dir)
            .env("KYUBI_SECRET_STORE_FIXTURE_NAME", name)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .unwrap()
    }

    fn ready(child: &mut std::process::Child) -> std::io::BufReader<std::process::ChildStdout> {
        let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
        loop {
            let mut line = String::new();
            assert_ne!(
                output.read_line(&mut line).unwrap(),
                0,
                "fixture exited before READY"
            );
            if line.trim_end().ends_with("READY") {
                return output;
            }
        }
    }

    #[test]
    fn initialization_is_serialized_between_processes_and_both_secrets_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let lease = kyubi_fs::FileLease::acquire(&dir.path().join(KEY_FILE)).unwrap();
        let mut a = process_fixture(dir.path(), "first");
        let mut b = process_fixture(dir.path(), "second");
        let _a_output = ready(&mut a);
        let _b_output = ready(&mut b);
        assert!(!dir.path().join(KEY_FILE).exists());
        drop(lease);
        a.stdin.take().unwrap().write_all(b"continue\n").unwrap();
        assert!(a.wait().unwrap().success());
        let winning_key = read_key(&dir.path().join(KEY_FILE)).unwrap();
        b.stdin.take().unwrap().write_all(b"continue\n").unwrap();
        assert!(b.wait().unwrap().success());
        assert_eq!(*read_key(&dir.path().join(KEY_FILE)).unwrap(), *winning_key);
        let reopened = SecretStore::open_existing(dir.path(), LIMIT).unwrap();
        for name in ["first", "second"] {
            assert_eq!(
                reopened
                    .resolve(&format!("kyubi:{name}"), LIMIT)
                    .unwrap()
                    .expose(),
                format!("fixture-{name}")
            );
        }
    }

    #[test]
    fn death_before_publication_releases_initialization_and_partial_temporary_is_not_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = process_fixture(dir.path(), "crash");
        let _output = ready(&mut child);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!dir.path().join(KEY_FILE).exists());
        let store = SecretStore::open(dir.path(), LIMIT).unwrap();
        store.put("after_crash", "retained").unwrap();
        assert_eq!(
            SecretStore::open_existing(dir.path(), LIMIT)
                .unwrap()
                .resolve("kyubi:after_crash", LIMIT)
                .unwrap()
                .expose(),
            "retained"
        );
        assert!(std::fs::read_dir(dir.path()).unwrap().any(|e| {
            e.unwrap()
                .path()
                .extension()
                .is_some_and(|extension| extension == "tmp")
        }));
    }

    #[test]
    fn damaged_or_missing_authority_is_preserved_and_existing_only_never_creates_it() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join(KEY_FILE);
        for bytes in [vec![], vec![7; KEY_BYTES - 1], vec![7; KEY_BYTES + 1]] {
            std::fs::write(&key, &bytes).unwrap();
            assert!(SecretStore::open(dir.path(), LIMIT).is_err());
            assert_eq!(std::fs::read(&key).unwrap(), bytes);
        }
        std::fs::remove_file(&key).unwrap();
        std::fs::write(dir.path().join("retained.secret"), b"ciphertext").unwrap();
        assert!(SecretStore::open(dir.path(), LIMIT).is_err());
        assert!(!key.exists());
        let fresh = dir.path().join("absent");
        assert!(SecretStore::open_existing(&fresh, LIMIT).is_err());
        assert!(!fresh.exists());
        assert!(SecretStore::open_existing(dir.path(), LIMIT).is_err());
        assert!(!key.exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_real_key_read_denial_never_changes_authority_or_encrypted_values() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::open(dir.path(), LIMIT).unwrap();
        store.put("retained", "fixture-value").unwrap();
        let path = dir.path().join(KEY_FILE);
        let before = read_key(&path).unwrap();
        let denied = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        // Win32 ERROR_SHARING_VIOLATION, an API constant. The pinned Rust standard
        // library classifies it as Uncategorized, not PermissionDenied.
        const SHARING_VIOLATION: i32 = 32;
        let blocked = read_key(&path).unwrap_err();
        assert_eq!(blocked.raw_os_error(), Some(SHARING_VIOLATION));
        assert!(matches!(SecretStore::open(dir.path(), LIMIT),
            Err(StoreError::Unavailable(kind)) if kind == blocked.kind()));
        assert!(matches!(SecretStore::open_existing(dir.path(), LIMIT),
            Err(StoreError::Unavailable(kind)) if kind == blocked.kind()));
        drop(denied);
        assert_eq!(*read_key(&path).unwrap(), *before);
        assert_eq!(
            SecretStore::open_existing(dir.path(), LIMIT)
                .unwrap()
                .resolve("kyubi:retained", LIMIT)
                .unwrap()
                .expose(),
            "fixture-value"
        );
    }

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
