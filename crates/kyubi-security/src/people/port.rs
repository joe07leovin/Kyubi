//! What the front door asks of whoever owns the people store. The front door never reads or
//! writes the store; it asks through this port, so the owner (the people service) is the only
//! writer while it runs.

use super::store::PeopleError;

/// A person who signed in or redeemed a code: what their session is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub name: String,
    /// The caller id (`admin.<name>` for the first admin).
    pub caller: String,
    pub role: String,
    /// Their sessions end when the store's count for them moves past this.
    pub epoch: u64,
}

/// Blocking calls: the front door makes them off its async threads (a password hash takes a
/// moment). `address` is the peer address as a word (the limits key on it); `now_ms` is wall
/// time.
pub trait PeoplePort: Send + Sync {
    /// Check a name and password.
    ///
    /// # Errors
    /// Wrong, waiting, too many from this address, or busy.
    fn sign_in(
        &self,
        name: &str,
        password: &str,
        address: &str,
        now_ms: i64,
    ) -> Result<SignedIn, PeopleError>;

    /// Spend a reset code: set the person's password, end the code and their earlier sessions.
    ///
    /// # Errors
    /// The code is not right, expired, used or ended; the password is not allowed; a limit; busy.
    fn redeem(
        &self,
        code: &str,
        password: &str,
        address: &str,
        now_ms: i64,
    ) -> Result<SignedIn, PeopleError>;

    /// Whether a session opened at `epoch` is still good: the person is there, enabled, and
    /// nothing has ended their sessions since.
    fn live(&self, name: &str, epoch: u64) -> bool;

    /// The shortest password taken, in characters (`password_chars` of the people policy):
    /// what the set-password page checks as it is typed.
    fn password_chars(&self) -> usize;

    /// The first admin was just made by the browser set-up: carry them into the store, and say
    /// who they are there. None when this port has no first run.
    ///
    /// # Errors
    /// The store cannot be changed.
    fn adopt_first_admin(&self, role: &str, now_ms: i64) -> Result<Option<SignedIn>, PeopleError>;
}
