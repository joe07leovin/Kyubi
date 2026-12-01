//! The typed requests and replies of the local channel. One request per connection; unknown
//! request types and unknown fields are refused. The reply to a reset carries the one-time code
//! to the command, which prints it; nothing here ever writes it to a log.

use kyubi_security::people::store::Row;

/// One person in `kyubi people list`: the store's row and, when the service knows it, the last sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRow {
    #[serde(flatten)]
    pub row: Row,
    pub last_sign_in_ms: Option<i64>,
}
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    List {},
    Reset {
        name: String,
        #[serde(default)]
        drop_keys: bool,
    },
    Disable {
        name: String,
    },
    Enable {
        name: String,
    },
}

/// A refusal in the words the command prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub word: String,
    pub message: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    List {
        rows: Vec<ListRow>,
        /// The people file changed outside Kyubi and is not yet sealed again.
        held: bool,
        /// The channel is the weaker container mode.
        weaker: bool,
    },
    Reset {
        name: String,
        code: String,
        expires_at_ms: i64,
        keys_dropped: u32,
        record: u64,
    },
    Done {
        name: String,
        record: u64,
    },
    Refused(Refusal),
}

impl std::fmt::Debug for Reply {
    // The code is never in a Debug string: a log of a reply cannot hold it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::List { rows, held, .. } => write!(f, "List({} rows, held {held})", rows.len()),
            Self::Reset { name, record, .. } => write!(f, "Reset({name}, record {record})"),
            Self::Done { name, record } => write!(f, "Done({name}, record {record})"),
            Self::Refused(r) => write!(f, "Refused({})", r.word),
        }
    }
}

impl Reply {
    pub fn refused(word: &str, message: impl Into<String>) -> Self {
        Self::Refused(Refusal {
            word: word.to_owned(),
            message: message.into(),
        })
    }

    /// The reply as bytes, in a buffer that is wiped when dropped (it may hold a code).
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(serde_json::to_vec(self).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_request_or_field_is_refused() {
        assert!(serde_json::from_str::<Request>(r#"{"request":"format_disk"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"request":"list","as_root":true}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"request":"reset"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"request":"reset","name":"Ana"}"#).is_ok());
    }

    #[test]
    fn a_reply_never_shows_its_code_in_debug() {
        let reply = Reply::Reset {
            name: "Ana".into(),
            code: "K7QF-2M9X-TR4C-8HJW".into(),
            expires_at_ms: 1,
            keys_dropped: 0,
            record: 2,
        };
        assert!(!format!("{reply:?}").contains("K7QF"));
    }
}
