//! The first run of a box, before anyone can sign in: the one-time code the installer printed,
//! the first admin, the recovery key, and the end of it. Kept in one owner-only file in the
//! state folder; once finished, nothing here can run again.
//!
//! - The code: 8 digits, only its salted hash kept; single use; 24 hours; 5 wrong tries in 10
//!   minutes lock it until a new code is made (`kyubi first-run code`).
//! - The admin: a name and a password of at least 12 characters, kept as PBKDF2-HMAC-SHA256.
//! - The recovery key: from the key port; it can be issued again until set-up finishes (a
//!   browser that lost the page gets a new one, the old one stops opening the data).
//! - Sign-in afterwards checks the password, with the same limit on wrong tries.

use crate::keys::{KeyProvider, RecoveryKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use subtle::ConstantTimeEq as _;

const FILE: &str = "first-run.json";
const SALT_BYTES: usize = 16;
/// PBKDF2 rounds for passwords (OWASP's figure for PBKDF2-HMAC-SHA256).
pub const PASSWORD_ROUNDS: u32 = 600_000;

/// The first run's policy (`first-run.toml` beside the configuration; these are the shipped
/// defaults, config/first-run.toml): code length and life, tries before a lock-out, password
/// and name bounds, and the state file's largest size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Policy {
    /// Digits of the one-time code.
    pub code_digits: u32,
    /// Longest typed code taken (the printed form with spaces around it); longer is refused unread.
    pub code_typed_bytes: usize,
    /// How long a one-time code is valid, in milliseconds.
    pub code_life_ms: i64,
    /// Wrong tries before a lock-out.
    pub tries: u32,
    /// How long a lock-out lasts after the last wrong try, in milliseconds.
    pub try_window_ms: i64,
    /// Shortest password, in characters.
    pub password_chars: usize,
    /// Longest password, in bytes.
    pub password_bytes: usize,
    /// Longest admin name, in characters.
    pub name_chars: usize,
    /// Largest first-run state file read, in bytes.
    pub state_bytes: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            code_digits: 8,
            code_typed_bytes: 32,
            code_life_ms: 24 * 60 * 60 * 1000,
            tries: 5,
            try_window_ms: 10 * 60 * 1000,
            password_chars: 12,
            password_bytes: 256,
            name_chars: 64,
            state_bytes: 64 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// No admin yet: the code, a name and a password.
    Admin,
    /// The admin exists: the recovery key, then finish.
    Recovery,
    /// Finished: sign in as usual.
    Done,
}

/// Why a first-run step was refused; never a code, password or key.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FirstRunError {
    /// Set-up is finished; the first run cannot run again.
    #[error("set-up is finished")]
    Finished,
    /// The admin exists already.
    #[error("the first admin exists already")]
    AdminExists,
    /// No code was made, or it was used.
    #[error("no one-time code is waiting; make one with `kyubi first-run code`")]
    NoCode,
    /// The code is older than a day.
    #[error("the one-time code has expired; make a new one with `kyubi first-run code`")]
    Expired,
    /// Too many wrong tries.
    #[error("too many wrong tries; wait 10 minutes or make a new code with `kyubi first-run code`")]
    Locked,
    /// The code is wrong.
    #[error("the one-time code is not right")]
    WrongCode,
    /// The name is empty, too long or holds a character that is not allowed.
    #[error("a name is 1 to 64 letters, digits, spaces, dots, hyphens or underscores")]
    BadName,
    /// The password is too short, too long or holds a control character.
    #[error("a password is at least 12 characters")]
    BadPassword,
    /// The step before this one is not done.
    #[error("that step is not open yet")]
    NotYet,
    /// Finishing needs "I have stored it".
    #[error("confirm that the recovery key is stored first")]
    NotStored,
    /// The state or the key store could not be read or written.
    #[error("the set-up state is not available")]
    Unavailable,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    code: Option<Code>,
    admin: Option<Admin>,
    #[serde(default)]
    recovery_issued: bool,
    #[serde(default)]
    finished: bool,
    #[serde(default)]
    tries: Tries,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Code {
    salt: String,
    hash: String,
    expires_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Admin {
    name: String,
    #[serde(default)]
    salt: String,
    #[serde(default)]
    hash: String,
    rounds: u32,
}

/// Wrong tries in the current window, for the code and for sign-in.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tries {
    since_ms: i64,
    count: u32,
}

impl Tries {
    fn locked(&self, now: i64, policy: &Policy) -> bool {
        self.count >= policy.tries && now - self.since_ms < policy.try_window_ms
    }
    fn wrong(&mut self, now: i64, policy: &Policy) {
        if now - self.since_ms >= policy.try_window_ms {
            self.since_ms = now;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
    }
}

pub struct FirstRun {
    path: PathBuf,
    keys: Arc<dyn KeyProvider>,
    rounds: NonZeroU32,
    lock: Mutex<()>,
    at_rest: Option<Arc<dyn AtRest>>,
    policy: Policy,
    /// The recovery key issued in this run of the program, handed out again until set-up
    /// finishes. Only in memory (zeroized on drop): never written, gone at finish or restart.
    pending: Mutex<Option<RecoveryKey>>,
}

/// Encryption at rest as the wizard turns it on: the program supplies where the site's key ring
/// and settings live. Called under the first run's lock, so two browsers never race.
pub trait AtRest: Send + Sync {
    /// A recovery key was just issued: make the site's key ring if there is none, and keep the
    /// new recovery key's copy of the master key in it, so this key is the one that restores
    /// the data.
    ///
    /// # Errors
    /// The ring cannot be made or written; the reason, never a key.
    fn keys_issued(&self) -> Result<(), String>;
    /// First run is finishing: encrypt new records from now on.
    ///
    /// # Errors
    /// The settings cannot be written or the ring cannot be opened.
    fn turn_on(&self) -> Result<(), String>;
}

fn random(bytes: &mut [u8]) -> Result<(), FirstRunError> {
    getrandom::fill(bytes).map_err(|_| FirstRunError::Unavailable)
}

/// A typed code without its spaces and dashes, if what is left is exactly the code's digits.
fn normal_code(typed: &str, policy: &Policy) -> Option<String> {
    if typed.len() > policy.code_typed_bytes {
        return None;
    }
    let digits: String = typed.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    (digits.len() == policy.code_digits as usize && digits.bytes().all(|b| b.is_ascii_digit()))
        .then_some(digits)
}

fn code_hash(salt: &[u8], code: &str) -> [u8; 32] {
    let digits: String = code.chars().filter(char::is_ascii_digit).collect();
    let mut hash = Sha256::new();
    hash.update(salt);
    hash.update(digits.as_bytes());
    hash.finalize().into()
}

/// A name people read: letters (any script), digits, spaces, `.`, `-` and `_`.
fn checked_name(name: &str, policy: &Policy) -> Result<String, FirstRunError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > policy.name_chars
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_'))
    {
        return Err(FirstRunError::BadName);
    }
    Ok(name.to_owned())
}

fn checked_password(password: &str, policy: &Policy) -> Result<(), FirstRunError> {
    if password.chars().count() < policy.password_chars
        || password.len() > policy.password_bytes
        || password.chars().any(char::is_control)
    {
        return Err(FirstRunError::BadPassword);
    }
    Ok(())
}

impl FirstRun {
    /// The first run kept in `dir` (the state folder), with keys from `keys`.
    pub fn new(dir: &Path, keys: Arc<dyn KeyProvider>) -> Self {
        Self::with_rounds(
            dir,
            keys,
            NonZeroU32::MIN.saturating_add(PASSWORD_ROUNDS - 1),
        )
    }

    /// The same with fewer password rounds, for tests.
    #[doc(hidden)]
    pub fn with_rounds(dir: &Path, keys: Arc<dyn KeyProvider>, rounds: NonZeroU32) -> Self {
        Self {
            path: dir.join(FILE),
            keys,
            rounds,
            lock: Mutex::new(()),
            at_rest: None,
            policy: Policy::default(),
            pending: Mutex::new(None),
        }
    }

    /// The same under a site's policy (`first-run.toml`).
    #[must_use]
    pub fn with_policy(mut self, policy: Policy) -> Self {
        self.policy = policy;
        self
    }

    /// The same, turning encryption at rest on as the wizard goes: the key ring at the recovery
    /// step, new records encrypted when first run finishes.
    #[must_use]
    pub fn with_at_rest(mut self, at_rest: Arc<dyn AtRest>) -> Self {
        self.at_rest = Some(at_rest);
        self
    }

    fn load(&self) -> Result<State, FirstRunError> {
        match kyubi_fs::read_bounded(
            &self.path,
            std::num::NonZeroUsize::MIN.saturating_add(self.policy.state_bytes.max(1) - 1),
        ) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| FirstRunError::Unavailable),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(_) => Err(FirstRunError::Unavailable),
        }
    }

    fn save(&self, state: &State) -> Result<(), FirstRunError> {
        let dir = self.path.parent().ok_or(FirstRunError::Unavailable)?;
        std::fs::create_dir_all(dir).map_err(|_| FirstRunError::Unavailable)?;
        let bytes = serde_json::to_vec_pretty(state).map_err(|_| FirstRunError::Unavailable)?;
        kyubi_fs::save_private(&self.path, &bytes).map_err(|_| FirstRunError::Unavailable)?;
        Ok(())
    }

    fn with<T>(
        &self,
        change: impl FnOnce(&mut State) -> Result<T, FirstRunError>,
    ) -> Result<T, FirstRunError> {
        let _held = self.lock.lock().map_err(|_| FirstRunError::Unavailable)?;
        let mut state = self.load()?;
        let before = serde_json::to_vec(&state).map_err(|_| FirstRunError::Unavailable)?;
        let result = change(&mut state);
        // Wrong tries count even when the step is refused.
        if serde_json::to_vec(&state).map_err(|_| FirstRunError::Unavailable)? != before {
            self.save(&state)?;
        }
        result
    }

    /// How many digits the one-time code has (its settings), so a page can format it as typed.
    pub fn code_digits(&self) -> u32 {
        self.policy.code_digits
    }

    /// The shortest password the first admin may choose, in characters.
    pub fn password_chars(&self) -> usize {
        self.policy.password_chars
    }

    /// Where the first run is.
    ///
    /// # Errors
    /// The state cannot be read.
    pub fn step(&self) -> Result<Step, FirstRunError> {
        let state = self.load()?;
        Ok(if state.finished {
            Step::Done
        } else if state.admin.is_some() {
            Step::Recovery
        } else {
            Step::Admin
        })
    }

    /// Whether a one-time code is waiting and has not expired (the first admin not yet made).
    ///
    /// # Errors
    /// The state cannot be read.
    pub fn code_waiting(&self, now_ms: i64) -> Result<bool, FirstRunError> {
        let state = self.load()?;
        Ok(!state.finished
            && state.admin.is_none()
            && state.code.is_some_and(|code| now_ms < code.expires_ms))
    }

    /// A new one-time code (`4821-7736`), replacing any earlier one; the wrong tries start again.
    ///
    /// # Errors
    /// Set-up is finished, or the state cannot be written.
    pub fn new_code(&self, now_ms: i64) -> Result<String, FirstRunError> {
        self.with(|state| {
            if state.finished {
                return Err(FirstRunError::Finished);
            }
            if state.admin.is_some() {
                return Err(FirstRunError::AdminExists);
            }
            let mut draw = [0_u8; 8];
            random(&mut draw)?;
            let number = u64::from_le_bytes(draw) % 10_u64.pow(self.policy.code_digits);
            let code = format!("{:04}-{:04}", number / 10_000, number % 10_000);
            let mut salt = [0_u8; SALT_BYTES];
            random(&mut salt)?;
            state.code = Some(Code {
                salt: kyubi_fs::hex::encode(&salt),
                hash: kyubi_fs::hex::encode(&code_hash(&salt, &code)),
                expires_ms: now_ms.saturating_add(self.policy.code_life_ms),
            });
            state.tries = Tries::default();
            Ok(code)
        })
    }

    /// Make the first admin with the installer's code; the code is used up. Returns the name.
    ///
    /// # Errors
    /// See [`FirstRunError`]; a wrong code counts towards the lock.
    pub fn create_admin(
        &self,
        code: &str,
        name: &str,
        password: &str,
        now_ms: i64,
    ) -> Result<String, FirstRunError> {
        self.with(|state| {
            if state.finished {
                return Err(FirstRunError::Finished);
            }
            if state.admin.is_some() {
                return Err(FirstRunError::AdminExists);
            }
            if state.tries.locked(now_ms, &self.policy) {
                return Err(FirstRunError::Locked);
            }
            let waiting = state.code.clone().ok_or(FirstRunError::NoCode)?;
            if now_ms >= waiting.expires_ms {
                state.code = None;
                return Err(FirstRunError::Expired);
            }
            let salt = kyubi_fs::hex::decode(&waiting.salt).ok_or(FirstRunError::Unavailable)?;
            let kept = kyubi_fs::hex::decode(&waiting.hash).ok_or(FirstRunError::Unavailable)?;
            // Typed as printed (`4821-7736`), or without the dash, or with spaces: the same code.
            let code = normal_code(code, &self.policy);
            if code.is_none()
                || !bool::from(
                    code_hash(&salt, code.as_deref().unwrap_or("")).ct_eq(kept.as_slice()),
                )
            {
                state.tries.wrong(now_ms, &self.policy);
                return Err(FirstRunError::WrongCode);
            }
            let name = checked_name(name, &self.policy)?;
            checked_password(password, &self.policy)?;
            let mut salt = [0_u8; SALT_BYTES];
            random(&mut salt)?;
            let mut hash = [0_u8; 32];
            ring::pbkdf2::derive(
                ring::pbkdf2::PBKDF2_HMAC_SHA256,
                self.rounds,
                &salt,
                password.as_bytes(),
                &mut hash,
            );
            state.code = None;
            state.tries = Tries::default();
            state.admin = Some(Admin {
                name: name.clone(),
                salt: kyubi_fs::hex::encode(&salt),
                hash: kyubi_fs::hex::encode(&hash),
                rounds: self.rounds.get(),
            });
            Ok(name)
        })
    }

    /// The recovery key for the admin to store: issued once, then the same key until set-up
    /// finishes (another session of the admin, a reloaded page). Kept only in memory, so after a
    /// restart a new key is issued and replaces the one before.
    ///
    /// # Errors
    /// No admin yet, set-up finished, or the key port refused.
    pub fn issue_recovery(&self) -> Result<RecoveryKey, FirstRunError> {
        self.with(|state| {
            if state.finished {
                return Err(FirstRunError::Finished);
            }
            if state.admin.is_none() {
                return Err(FirstRunError::NotYet);
            }
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| FirstRunError::Unavailable)?;
            if let Some(key) = pending.as_ref() {
                return Ok(key.again());
            }
            let key = self
                .keys
                .issue_recovery()
                .map_err(|_| FirstRunError::Unavailable)?;
            if let Some(at_rest) = &self.at_rest {
                // The key is not shown unless the ring holds its copy: a refused step issues a
                // new key the next time, and the earlier one opens nothing.
                at_rest
                    .keys_issued()
                    .map_err(|_| FirstRunError::Unavailable)?;
            }
            state.recovery_issued = true;
            *pending = Some(key.again());
            Ok(key)
        })
    }

    /// End the first run; `stored` is the person's "I have stored it".
    ///
    /// # Errors
    /// Not stored, no recovery key issued yet, or already finished.
    pub fn finish(&self, stored: bool) -> Result<(), FirstRunError> {
        self.with(|state| {
            if state.finished {
                return Err(FirstRunError::Finished);
            }
            if !state.recovery_issued {
                return Err(FirstRunError::NotYet);
            }
            if !stored {
                return Err(FirstRunError::NotStored);
            }
            if let Some(at_rest) = &self.at_rest {
                at_rest.turn_on().map_err(|_| FirstRunError::Unavailable)?;
            }
            state.finished = true;
            // The key is the person's now: none is kept to hand out again.
            if let Ok(mut pending) = self.pending.lock() {
                *pending = None;
            }
            Ok(())
        })
    }

    /// The first admin's name, once made.
    ///
    /// # Errors
    /// The state cannot be read.
    pub fn admin_name(&self) -> Result<Option<String>, FirstRunError> {
        Ok(self.load()?.admin.map(|a| a.name))
    }

    /// The first admin's password as kept, for the people store to carry over (once). None when
    /// there is no admin, or the people store has them already (released).
    ///
    /// # Errors
    /// The state cannot be read.
    pub fn admin_credentials(&self) -> Result<Option<AdminCredentials>, FirstRunError> {
        Ok(self
            .load()?
            .admin
            .filter(|a| !a.hash.is_empty())
            .map(|a| AdminCredentials {
                name: a.name,
                salt: a.salt,
                hash: a.hash,
                rounds: a.rounds,
            }))
    }

    /// The people store holds the admin now: the password stays nowhere else.
    ///
    /// # Errors
    /// The state cannot be written.
    pub fn release_admin_secret(&self) -> Result<(), FirstRunError> {
        self.with(|state| {
            if let Some(admin) = state.admin.as_mut() {
                admin.salt = String::new();
                admin.hash = String::new();
            }
            Ok(())
        })
    }
}

/// The first admin's password hash, handed to the people store.
#[derive(Clone)]
pub struct AdminCredentials {
    pub name: String,
    pub salt: String,
    pub hash: String,
    pub rounds: u32,
}

impl std::fmt::Debug for AdminCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AdminCredentials(..)")
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod policy_tests {
    #[test]
    fn the_shipped_policy_file_equals_the_defaults() {
        let shipped: super::Policy =
            toml::from_str(include_str!("../../../config/first-run.toml")).expect("valid");
        assert_eq!(shipped, super::Policy::default());
    }
}
