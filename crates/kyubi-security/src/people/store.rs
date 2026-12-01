//! The people store: every password person, with the pure changes to it.
//!
//! A change never touches a file: it takes the store and returns the next one. The service
//! seals the change in the access log first and saves second ([`StoreFiles::stage`] then
//! [`StoreFiles::commit`]), so a change whose record cannot be sealed is never applied.

use super::{Policy, code};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

pub const FILE: &str = "people.json";
/// The next store, written before its record is sealed and renamed over [`FILE`] after.
pub const NEXT: &str = "people.json.next";

/// Why a change or a sign-in was refused; never a password, a code or a hash.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PeopleError {
    #[error("no such person")]
    NoSuchPerson,
    #[error("that person is disabled; enable them first")]
    Disabled,
    #[error("that name is taken")]
    Exists,
    #[error("a name is 1 to {0} letters, digits, spaces, dots, hyphens or underscores")]
    BadName(usize),
    #[error("a password is at least {0} characters")]
    BadPassword(usize),
    #[error("the code is not right")]
    CodeNotRight,
    #[error("the code has expired; ask for a new link")]
    CodeExpired,
    #[error("the code was used already; ask for a new link")]
    CodeUsed,
    #[error("the code was ended when the person was disabled; ask for a new link")]
    CodeEnded,
    #[error("the name or password is not right")]
    WrongSignIn,
    #[error("too many wrong tries; wait {0} seconds")]
    Wait(i64),
    #[error("too many tries from this address; wait a minute")]
    AddressLimit,
    #[error("too many reset codes tried on this box just now; wait a minute")]
    BoxLimit,
    #[error("the box is busy; try again")]
    Busy,
    #[error("the people file changed outside Kyubi; seal it with `kyubi people` on the box")]
    StoreChanged,
    #[error("the people store is full")]
    Full,
    #[error("the people store is not available")]
    Unavailable,
}

/// A password kept as PBKDF2-HMAC-SHA256: salt, hash and rounds (hex).
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Password {
    salt: String,
    hash: String,
    rounds: u32,
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeState {
    Live,
    Used,
    /// Ended by disabling the person.
    Ended,
}

/// A reset code as kept: salted hash only.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetCode {
    salt: String,
    hash: String,
    pub issued_ms: i64,
    pub expires_ms: i64,
    state: CodeState,
}

impl std::fmt::Debug for ResetCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ResetCode(..)")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub name: String,
    /// The caller id the front door gives their sessions (`admin.<name>` for the first admin).
    pub caller: String,
    pub role: String,
    pub enabled: bool,
    pub password: Option<Password>,
    pub code: Option<ResetCode>,
    /// Counts what ends their sessions: a reset, a redeem, a disable.
    pub epoch: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    pub version: u64,
    pub people: Vec<Person>,
}

/// One row of `kyubi people list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    pub role: String,
    pub enabled: bool,
    pub password_set: bool,
    pub passkeys: u32,
    pub link_waiting: bool,
}

/// A reset: the next store, and the code to print once.
pub struct Reset {
    pub store: Store,
    pub code: Zeroizing<String>,
    pub expires_ms: i64,
    pub keys_dropped: u32,
}

pub fn checked_name(name: &str, policy: &Policy) -> Result<String, PeopleError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > policy.name_chars
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_'))
    {
        return Err(PeopleError::BadName(policy.name_chars));
    }
    Ok(name.to_owned())
}

/// A password long enough, not too large, with no control character: checked before any hash.
pub fn checked_password(password: &str, policy: &Policy) -> Result<(), PeopleError> {
    if password.len() > policy.password_bytes
        || password.chars().count() < policy.password_chars
        || password.chars().any(char::is_control)
    {
        return Err(PeopleError::BadPassword(policy.password_chars));
    }
    Ok(())
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The password kept as PBKDF2-HMAC-SHA256 with a fresh salt.
///
/// # Errors
/// The system has no random source.
pub fn hash_password(password: &str, rounds: NonZeroU32) -> Result<Password, PeopleError> {
    let mut salt = [0_u8; 16];
    getrandom::fill(&mut salt).map_err(|_| PeopleError::Unavailable)?;
    let mut hash = [0_u8; 32];
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        rounds,
        &salt,
        password.as_bytes(),
        &mut hash,
    );
    Ok(Password {
        salt: kyubi_fs::hex::encode(&salt),
        hash: kyubi_fs::hex::encode(&hash),
        rounds: rounds.get(),
    })
}

impl Password {
    /// Whether `password` is the one kept.
    pub fn verify(&self, password: &str) -> bool {
        let (Some(salt), Some(hash), Some(rounds)) = (
            kyubi_fs::hex::decode(&self.salt),
            kyubi_fs::hex::decode(&self.hash),
            NonZeroU32::new(self.rounds),
        ) else {
            return false;
        };
        ring::pbkdf2::verify(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            rounds,
            &salt,
            password.as_bytes(),
            &hash,
        )
        .is_ok()
    }

    /// Carry over a password hashed elsewhere (the first admin's, from `first-run.json`).
    pub fn carried(salt: String, hash: String, rounds: u32) -> Self {
        Self { salt, hash, rounds }
    }
}

impl Store {
    pub fn find(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        self.people.iter().position(|p| same_name(&p.name, name))
    }

    pub fn row(person: &Person) -> Row {
        Row {
            name: person.name.clone(),
            role: person.role.clone(),
            enabled: person.enabled,
            password_set: person.password.is_some(),
            passkeys: 0,
            link_waiting: person
                .code
                .as_ref()
                .is_some_and(|c| c.state == CodeState::Live),
        }
    }

    pub fn list(&self) -> Vec<Row> {
        self.people.iter().map(Self::row).collect()
    }

    fn next(&self) -> Self {
        let mut next = self.clone();
        next.version = self.version.saturating_add(1);
        next
    }

    /// A person with this password, carried over (migration): enabled, no code.
    ///
    /// # Errors
    /// The name is taken or the store is full.
    pub fn with_person(&self, person: Person, policy: &Policy) -> Result<Self, PeopleError> {
        if self.find(&person.name).is_some() {
            return Err(PeopleError::Exists);
        }
        if self.people.len() >= policy.people_max {
            return Err(PeopleError::Full);
        }
        let mut next = self.next();
        next.people.push(person);
        Ok(next)
    }

    /// A new one-time code for `name`: any earlier code and every session of theirs end.
    /// `--drop-keys` has nothing to drop before passkeys exist.
    ///
    /// # Errors
    /// No such person, they are disabled, or the system has no random source.
    pub fn reset(&self, name: &str, now_ms: i64, policy: &Policy) -> Result<Reset, PeopleError> {
        let at = self.find(name).ok_or(PeopleError::NoSuchPerson)?;
        if !self.people[at].enabled {
            return Err(PeopleError::Disabled);
        }
        let code = code::fresh().map_err(|_| PeopleError::Unavailable)?;
        let mut salt = [0_u8; code::SALT_BYTES];
        getrandom::fill(&mut salt).map_err(|_| PeopleError::Unavailable)?;
        let normal = code::normal(&code, usize::MAX).ok_or(PeopleError::Unavailable)?;
        let expires_ms = now_ms.saturating_add(policy.code_life_ms);
        let mut store = self.next();
        let person = &mut store.people[at];
        person.code = Some(ResetCode {
            salt: kyubi_fs::hex::encode(&salt),
            hash: kyubi_fs::hex::encode(&code::hash(&salt, &normal)),
            issued_ms: now_ms,
            expires_ms,
            state: CodeState::Live,
        });
        person.epoch = person.epoch.saturating_add(1);
        Ok(Reset {
            store,
            code,
            expires_ms,
            keys_dropped: 0,
        })
    }

    /// Sign-in refused, sessions ended, code ended.
    ///
    /// # Errors
    /// No such person.
    pub fn disable(&self, name: &str) -> Result<Self, PeopleError> {
        let at = self.find(name).ok_or(PeopleError::NoSuchPerson)?;
        let mut store = self.next();
        let person = &mut store.people[at];
        person.enabled = false;
        person.epoch = person.epoch.saturating_add(1);
        if let Some(code) = person.code.as_mut()
            && code.state == CodeState::Live
        {
            code.state = CodeState::Ended;
        }
        Ok(store)
    }

    /// Sign-in taken again; the password and keys are as they were.
    ///
    /// # Errors
    /// No such person.
    pub fn enable(&self, name: &str) -> Result<Self, PeopleError> {
        let at = self.find(name).ok_or(PeopleError::NoSuchPerson)?;
        let mut store = self.next();
        store.people[at].enabled = true;
        Ok(store)
    }

    /// Whose code this is, with its state checked: the person's index.
    ///
    /// Every person with a code is compared, so the time does not say which one matched.
    ///
    /// # Errors
    /// The code is not right, expired, used, ended, or its person disabled.
    pub fn code_owner(&self, normal: &str, now_ms: i64) -> Result<usize, PeopleError> {
        let mut found = None;
        for (at, person) in self.people.iter().enumerate() {
            let Some(kept) = &person.code else { continue };
            let (Some(salt), Some(hash)) = (
                kyubi_fs::hex::decode(&kept.salt),
                kyubi_fs::hex::decode(&kept.hash),
            ) else {
                continue;
            };
            if code::matches(&salt, &hash, normal) {
                found = Some(at);
            }
        }
        let at = found.ok_or(PeopleError::CodeNotRight)?;
        let person = &self.people[at];
        let kept = person.code.as_ref().ok_or(PeopleError::CodeNotRight)?;
        match kept.state {
            CodeState::Used => return Err(PeopleError::CodeUsed),
            CodeState::Ended => return Err(PeopleError::CodeEnded),
            CodeState::Live => {}
        }
        if !person.enabled {
            return Err(PeopleError::Disabled);
        }
        if now_ms >= kept.expires_ms {
            return Err(PeopleError::CodeExpired);
        }
        Ok(at)
    }

    /// The code is used up, the password is set, their earlier sessions end.
    pub fn redeemed(&self, at: usize, password: Password) -> Self {
        let mut store = self.next();
        let person = &mut store.people[at];
        person.password = Some(password);
        if let Some(code) = person.code.as_mut() {
            code.state = CodeState::Used;
        }
        person.epoch = person.epoch.saturating_add(1);
        store
    }

    /// The bytes the store is kept as.
    ///
    /// # Errors
    /// The store does not encode.
    pub fn to_bytes(&self) -> Result<Vec<u8>, PeopleError> {
        serde_json::to_vec_pretty(self).map_err(|_| PeopleError::Unavailable)
    }
}

/// SHA-256 of the bytes a store is kept as.
pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Constant-time equality of two digests.
pub fn same_digest(a: &[u8; 32], b: &[u8; 32]) -> bool {
    bool::from(a.ct_eq(b))
}

/// The store's files in the state folder: the live one and the one being changed.
pub struct StoreFiles {
    dir: PathBuf,
    state_bytes: usize,
}

type Loaded = (Store, [u8; 32]);

impl StoreFiles {
    pub fn new(dir: &Path, policy: &Policy) -> Self {
        Self {
            dir: dir.to_path_buf(),
            state_bytes: policy.state_bytes,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    pub fn next_path(&self) -> PathBuf {
        self.dir.join(NEXT)
    }

    fn read(&self, path: &Path) -> Result<Option<Loaded>, PeopleError> {
        let limit = std::num::NonZeroUsize::MIN.saturating_add(self.state_bytes.max(1) - 1);
        match kyubi_fs::read_bounded(path, limit) {
            Ok(bytes) => {
                let store = serde_json::from_slice(&bytes).map_err(|_| PeopleError::Unavailable)?;
                Ok(Some((store, digest(&bytes))))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(PeopleError::Unavailable),
        }
    }

    /// The live store and its digest; none when there is no file yet.
    ///
    /// # Errors
    /// The file cannot be read or is not a store.
    pub fn load(&self) -> Result<Option<Loaded>, PeopleError> {
        self.read(&self.path())
    }

    /// The store written for a change that may not have been finished.
    ///
    /// # Errors
    /// The file cannot be read or is not a store.
    pub fn pending(&self) -> Result<Option<Loaded>, PeopleError> {
        self.read(&self.next_path())
    }

    /// Write `store` as the next store (owner-only, and given to `account` before it is
    /// named, when one is given); returns its digest.
    ///
    /// # Errors
    /// The store does not encode or the file cannot be written.
    pub fn stage(
        &self,
        store: &Store,
        account: Option<&kyubi_fs::Account>,
    ) -> Result<[u8; 32], PeopleError> {
        let bytes = store.to_bytes()?;
        std::fs::create_dir_all(&self.dir).map_err(|_| PeopleError::Unavailable)?;
        match account {
            Some(account) => kyubi_fs::save_private_for(&self.next_path(), &bytes, account),
            None => kyubi_fs::save_private(&self.next_path(), &bytes),
        }
        .map_err(|_| PeopleError::Unavailable)?;
        Ok(digest(&bytes))
    }

    /// The staged store becomes the live one.
    ///
    /// # Errors
    /// The rename fails.
    pub fn commit(&self) -> Result<(), PeopleError> {
        kyubi_fs::rename(&self.next_path(), &self.path()).map_err(|_| PeopleError::Unavailable)?;
        kyubi_fs::sync_dir(&self.dir).map_err(|_| PeopleError::Unavailable)
    }

    /// The staged store was never sealed: it goes.
    pub fn discard(&self) {
        let _ = std::fs::remove_file(self.next_path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rounds() -> NonZeroU32 {
        NonZeroU32::new(2).expect("nonzero")
    }

    fn ana() -> Person {
        Person {
            name: "Ana Silva".into(),
            caller: "admin.Ana_Silva".into(),
            role: "operator".into(),
            enabled: true,
            password: Some(hash_password("old password 1", rounds()).expect("hash")),
            code: None,
            epoch: 0,
        }
    }

    fn store() -> Store {
        Store::default()
            .with_person(ana(), &Policy::default())
            .expect("added")
    }

    #[test]
    fn a_reset_issues_a_code_that_redeems_once_and_ends_sessions() {
        let policy = Policy::default();
        let reset = store().reset("ana silva", 1000, &policy).expect("reset");
        assert_eq!(reset.store.version, 2);
        assert_eq!(reset.store.people[0].epoch, 1);
        let normal = code::normal(&reset.code, 64).expect("normal");
        let at = reset.store.code_owner(&normal, 2000).expect("live");
        let after = reset.store.redeemed(
            at,
            hash_password("new password 22", rounds()).expect("hash"),
        );
        assert!(
            after.people[0]
                .password
                .as_ref()
                .expect("set")
                .verify("new password 22")
        );
        assert!(
            !after.people[0]
                .password
                .as_ref()
                .expect("set")
                .verify("old password 1")
        );
        assert_eq!(after.people[0].epoch, 2);
        assert_eq!(after.code_owner(&normal, 2000), Err(PeopleError::CodeUsed));
    }

    #[test]
    fn a_code_expires_dies_with_a_new_one_and_with_a_disable() {
        let policy = Policy::default();
        let first = store().reset("Ana Silva", 0, &policy).expect("reset");
        let normal = code::normal(&first.code, 64).expect("normal");
        assert_eq!(
            first.store.code_owner(&normal, policy.code_life_ms),
            Err(PeopleError::CodeExpired)
        );
        let second = first.store.reset("Ana Silva", 5, &policy).expect("again");
        assert_eq!(
            second.store.code_owner(&normal, 6),
            Err(PeopleError::CodeNotRight)
        );
        let second_code = code::normal(&second.code, 64).expect("normal");
        let off = second.store.disable("Ana Silva").expect("disabled");
        assert_eq!(off.code_owner(&second_code, 6), Err(PeopleError::CodeEnded));
        assert_eq!(
            off.reset("Ana Silva", 7, &policy).err(),
            Some(PeopleError::Disabled)
        );
        let on = off.enable("Ana Silva").expect("enabled");
        assert!(on.people[0].password.is_some());
        assert_eq!(on.code_owner(&second_code, 6), Err(PeopleError::CodeEnded));
    }

    #[test]
    fn names_and_passwords_are_checked_before_any_hash() {
        let policy = Policy::default();
        assert!(checked_name("Ana\u{202e}x", &policy).is_err());
        assert!(checked_name("a\nb", &policy).is_err());
        assert!(checked_name(&"x".repeat(65), &policy).is_err());
        assert!(checked_name("  Rui Costa ", &policy).is_ok());
        assert!(checked_password(&"p".repeat(1_000_000), &policy).is_err());
        assert!(checked_password("short", &policy).is_err());
        assert!(checked_password("twelve chars\u{7}", &policy).is_err());
    }

    #[test]
    fn debug_never_shows_a_hash_or_a_code() {
        let reset = store()
            .reset("Ana Silva", 0, &Policy::default())
            .expect("reset");
        let text = format!("{:?}", reset.store);
        assert!(!text.contains("salt") && !text.contains("hash"));
    }

    #[test]
    fn the_files_stage_then_commit_and_a_discard_leaves_the_live_one() {
        let dir = tempfile::tempdir().expect("dir");
        let files = StoreFiles::new(dir.path(), &Policy::default());
        assert!(files.load().expect("no file").is_none());
        let first = store();
        let digest = files.stage(&first, None).expect("staged");
        assert!(files.load().expect("none").is_none());
        assert_eq!(files.pending().expect("p").expect("some").1, digest);
        files.commit().expect("committed");
        assert_eq!(files.load().expect("l").expect("some").1, digest);
        files
            .stage(&first.disable("Ana Silva").expect("d"), None)
            .expect("staged");
        files.discard();
        assert_eq!(files.load().expect("l").expect("some").1, digest);
        assert!(files.pending().expect("p").is_none());
    }
}
