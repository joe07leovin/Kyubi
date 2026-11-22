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
const CODE_DIGITS: u32 = 8;
/// Longest typed code taken (the printed form with spaces around it); longer is refused unread.
const CODE_TYPED_BYTES: usize = 32;
const CODE_LIFE_MS: i64 = 24 * 60 * 60 * 1000;
const TRIES: u32 = 5;
const TRY_WINDOW_MS: i64 = 10 * 60 * 1000;
const PASSWORD_CHARS: usize = 12;
const PASSWORD_BYTES: usize = 256;
const NAME_CHARS: usize = 64;
const SALT_BYTES: usize = 16;
/// PBKDF2 rounds for passwords (OWASP's figure for PBKDF2-HMAC-SHA256).
pub const PASSWORD_ROUNDS: u32 = 600_000;
const STATE_BYTES: usize = 64 * 1024;

/// Where the first run is.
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
    /// The name or password is not right.
    #[error("the name or password is not right")]
    WrongSignIn,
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
    salt: String,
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
    fn locked(&self, now: i64) -> bool {
        self.count >= TRIES && now - self.since_ms < TRY_WINDOW_MS
    }
    fn wrong(&mut self, now: i64) {
        if now - self.since_ms >= TRY_WINDOW_MS {
            self.since_ms = now;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
    }
}

/// The first run of one box.
pub struct FirstRun {
    path: PathBuf,
    keys: Arc<dyn KeyProvider>,
    rounds: NonZeroU32,
    lock: Mutex<()>,
    at_rest: Option<Arc<dyn AtRest>>,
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
        .collect()
}

fn random(bytes: &mut [u8]) -> Result<(), FirstRunError> {
    getrandom::fill(bytes).map_err(|_| FirstRunError::Unavailable)
}

/// A typed code without its spaces and dashes, if what is left is exactly the code's digits.
fn normal_code(typed: &str) -> Option<String> {
    if typed.len() > CODE_TYPED_BYTES {
        return None;
    }
    let digits: String = typed.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    (digits.len() == CODE_DIGITS as usize && digits.bytes().all(|b| b.is_ascii_digit()))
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
fn checked_name(name: &str) -> Result<String, FirstRunError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > NAME_CHARS
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_'))
    {
        return Err(FirstRunError::BadName);
    }
    Ok(name.to_owned())
}

fn checked_password(password: &str) -> Result<(), FirstRunError> {
    if password.chars().count() < PASSWORD_CHARS
        || password.len() > PASSWORD_BYTES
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
        }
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
            std::num::NonZeroUsize::MIN.saturating_add(STATE_BYTES - 1),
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
        let (temporary, file) =
            kyubi_fs::create_temporary(&self.path).map_err(|_| FirstRunError::Unavailable)?;
        drop(file);
        let written = kyubi_fs::owner_only(&temporary)
            .and_then(|()| std::fs::write(&temporary, &bytes))
            .and_then(|()| kyubi_fs::rename(&temporary, &self.path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
            return Err(FirstRunError::Unavailable);
        }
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
            let number = u64::from_le_bytes(draw) % 10_u64.pow(CODE_DIGITS);
            let code = format!("{:04}-{:04}", number / 10_000, number % 10_000);
            let mut salt = [0_u8; SALT_BYTES];
            random(&mut salt)?;
            state.code = Some(Code {
                salt: hex(&salt),
                hash: hex(&code_hash(&salt, &code)),
                expires_ms: now_ms.saturating_add(CODE_LIFE_MS),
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
            if state.tries.locked(now_ms) {
                return Err(FirstRunError::Locked);
            }
            let waiting = state.code.clone().ok_or(FirstRunError::NoCode)?;
            if now_ms >= waiting.expires_ms {
                state.code = None;
                return Err(FirstRunError::Expired);
            }
            let salt = unhex(&waiting.salt).ok_or(FirstRunError::Unavailable)?;
            let kept = unhex(&waiting.hash).ok_or(FirstRunError::Unavailable)?;
            // Typed as printed (`4821-7736`), or without the dash, or with spaces: the same code.
            let code = normal_code(code);
            if code.is_none()
                || !bool::from(
                    code_hash(&salt, code.as_deref().unwrap_or("")).ct_eq(kept.as_slice()),
                )
            {
                state.tries.wrong(now_ms);
                return Err(FirstRunError::WrongCode);
            }
            let name = checked_name(name)?;
            checked_password(password)?;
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
                salt: hex(&salt),
                hash: hex(&hash),
                rounds: self.rounds.get(),
            });
            Ok(name)
        })
    }

    /// A recovery key for the admin to store; may be asked again until set-up finishes, each
    /// new key replacing the one before.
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
            Ok(())
        })
    }

    /// Check a sign-in; returns the admin's name.
    ///
    /// # Errors
    /// Wrong name or password (counted), locked, or no admin yet.
    pub fn sign_in(
        &self,
        name: &str,
        password: &str,
        now_ms: i64,
    ) -> Result<String, FirstRunError> {
        self.with(|state| {
            if state.tries.locked(now_ms) {
                return Err(FirstRunError::Locked);
            }
            let admin = state.admin.clone().ok_or(FirstRunError::NotYet)?;
            let salt = unhex(&admin.salt).ok_or(FirstRunError::Unavailable)?;
            let hash = unhex(&admin.hash).ok_or(FirstRunError::Unavailable)?;
            let rounds = NonZeroU32::new(admin.rounds).ok_or(FirstRunError::Unavailable)?;
            let password_ok = password.len() <= PASSWORD_BYTES
                && ring::pbkdf2::verify(
                    ring::pbkdf2::PBKDF2_HMAC_SHA256,
                    rounds,
                    &salt,
                    password.as_bytes(),
                    &hash,
                )
                .is_ok();
            let name_ok = bool::from(name.trim().as_bytes().ct_eq(admin.name.as_bytes()));
            if !(password_ok && name_ok) {
                state.tries.wrong(now_ms);
                return Err(FirstRunError::WrongSignIn);
            }
            state.tries = Tries::default();
            Ok(admin.name)
        })
    }
}

#[cfg(test)]
mod tests;
