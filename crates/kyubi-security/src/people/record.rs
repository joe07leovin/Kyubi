//! The sealed record of one change to who can sign in: who, which account, what, when, and the
//! version and digest of the store it made. Never a password, a hash, a code or a key's
//! private part: a record is words and numbers only.

use serde::{Deserialize, Serialize};

const KIND: &str = "PeopleChange";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum Action {
    /// A person was added with this role.
    Added {
        role: String,
    },
    /// The first admin was carried over from `first-run.json`.
    Migrated,
    /// A reset link was issued.
    ResetIssued {
        expires_at_ms: i64,
        keys_dropped: u32,
    },
    /// The person set their password.
    PasswordSet,
    Disabled,
    Enabled,
    RoleSet {
        role: String,
    },
    /// A redeem was refused, with its word (a limit, a used code, ...).
    RedeemRefused {
        reason: String,
    },
    /// The people file was found changed outside Kyubi, and a box-local change sealed it again.
    Resealed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "by")]
pub enum By {
    /// An admin in the browser.
    Person { caller: String, how: String },
    /// Someone on the box: what the operating system said they are, never what they typed.
    BoxLocal {
        os_account: String,
        os_id: String,
        how: String,
    },
    /// The person, with the code that was issued at this time.
    Redeemed { code_issued_at_ms: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleChange {
    pub at_ms: i64,
    /// The person the change is about (their name); empty for a change of the store as a whole.
    pub account: String,
    #[serde(flatten)]
    pub action: Action,
    #[serde(flatten)]
    pub by: By,
    pub store_version: u64,
    /// SHA-256 of the people file after the change, in hex.
    pub store_digest: String,
}

impl PeopleChange {
    /// Words and numbers only: checked before a record is sealed and after it is read.
    pub fn plain(&self) -> bool {
        let words = [&self.account, &self.store_digest];
        words
            .iter()
            .all(|w| w.len() <= 256 && !w.chars().any(char::is_control))
    }
}

impl std::fmt::Display for PeopleChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match &self.action {
            Action::Added { role } => format!("added as {role}"),
            Action::Migrated => "carried over from first-run".to_owned(),
            Action::ResetIssued { keys_dropped, .. } => {
                format!("reset link issued ({keys_dropped} keys dropped)")
            }
            Action::PasswordSet => "password set".to_owned(),
            Action::Disabled => "disabled".to_owned(),
            Action::Enabled => "enabled".to_owned(),
            Action::RoleSet { role } => format!("role set to {role}"),
            Action::RedeemRefused { reason } => format!("redeem refused ({reason})"),
            Action::Resealed => "store sealed again".to_owned(),
        };
        let by = match &self.by {
            By::Person { caller, .. } => format!("by {caller}"),
            By::BoxLocal {
                os_account, how, ..
            } => format!("on the box by {os_account} ({how})"),
            By::Redeemed { .. } => "by the person's own link".to_owned(),
        };
        write!(f, "people: {} {what} {by}", self.account)
    }
}

impl kyubi_core::RecordKind for PeopleChange {
    const NAMES: &'static [&'static str] = &[KIND];
    fn encode_body(&self, enc: &mut kyubi_core::Encoder) {
        enc.bytes(&serde_json::to_vec(self).unwrap_or_default());
    }
    fn decode_body(
        _: &str,
        _: u32,
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, kyubi_core::DecodeError> {
        let change: Self = serde_json::from_slice(dec.bytes()?).map_err(|_| refused())?;
        change.plain().then_some(change).ok_or_else(refused)
    }
}

fn refused() -> kyubi_core::DecodeError {
    kyubi_core::DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
        kind: KIND.into(),
        reason: "an unreadable people record".into(),
    })
}

/// The owners of this module's record kind, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<PeopleChange>()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change() -> PeopleChange {
        PeopleChange {
            at_ms: 5,
            account: "Ana Silva".into(),
            action: Action::ResetIssued {
                expires_at_ms: 9,
                keys_dropped: 0,
            },
            by: By::BoxLocal {
                os_account: "root".into(),
                os_id: "0".into(),
                how: "channel".into(),
            },
            store_version: 3,
            store_digest: "ab".repeat(32),
        }
    }

    #[test]
    fn a_record_reads_back_as_sealed() {
        let text = serde_json::to_vec(&change()).expect("json");
        let back: PeopleChange = serde_json::from_slice(&text).expect("reads");
        assert_eq!(back, change());
        assert!(!String::from_utf8_lossy(&text).contains("password"));
    }

    #[test]
    fn a_record_with_a_control_character_is_refused() {
        let mut bad = change();
        bad.account = "a\u{7}b".into();
        assert!(!bad.plain());
    }
}
