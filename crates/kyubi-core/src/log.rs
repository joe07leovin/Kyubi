//! Log identity: which edge a log belongs to, which kind of log it is, and
//! references to records across logs (ADR 0004).

use std::fmt;
use std::str::FromStr;

use crate::encoding::{Decoder, Encoder, GENESIS_TAG};
use crate::error::{DecodeError, ValueError};
use crate::id::{Hash32, SeqId};

/// Identifies one Kyubi Edge installation, e.g. `pbg-salts-edge01`.
///
/// Lowercase ASCII letters, digits and `-`; 1 to 64 characters; no leading or
/// trailing `-`. Use a stable collector identity. A reinstalled or replaced
/// edge gets a new `EdgeId`: a chain is never restarted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EdgeId(String);

impl EdgeId {
    /// The longest accepted id, in bytes.
    pub const MAX_LEN: usize = 64;

    /// Creates an edge id. Fails unless `value` follows the format above.
    ///
    /// # Errors
    /// The id is not 1–64 lowercase ASCII letters, digits or hyphens, or starts or ends with a hyphen.
    pub fn new(value: impl Into<String>) -> Result<Self, ValueError> {
        let value = value.into();
        let valid = (1..=Self::MAX_LEN).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !value.starts_with('-')
            && !value.ends_with('-');
        if valid {
            Ok(Self(value))
        } else {
            Err(ValueError::InvalidEdgeId { value })
        }
    }

    /// Returns the id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EdgeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which of an edge's logs. Codes are part of the hash encoding and are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum LogKind {
    /// Readings sealed by the edge.
    Raw = 1,
    /// Records the cloud derives from the raw log (check results, tombstones), sealed by the cloud.
    Derived = 2,
    /// The history of mapping changes, sealed by the edge when a mapping is imported (ADR 0009).
    Mapping = 3,
    /// Sealed command requests and review outcomes (ADR 0012).
    Write = 4,
    /// Plant rule evidence, independently sealed.
    Rules = 5,
    /// Rule, binding, settings and pack revisions.
    Definitions = 6,
    /// Sealed entrance decisions: every change and refusal at the front door.
    Access = 7,
}

impl LogKind {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Raw),
            2 => Some(Self::Derived),
            3 => Some(Self::Mapping),
            4 => Some(Self::Write),
            5 => Some(Self::Rules),
            6 => Some(Self::Definitions),
            7 => Some(Self::Access),
            _ => None,
        }
    }

    /// The log kind with this name, as in a log id (`edge/name`) and the kinds table.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "raw" => LogKind::Raw,
            "derived" => LogKind::Derived,
            "mapping" => LogKind::Mapping,
            "write" => LogKind::Write,
            "rules" => LogKind::Rules,
            "definitions" => LogKind::Definitions,
            "access" => LogKind::Access,
            _ => return None,
        })
    }

    /// The log kind's name, as in a log id (`edge/name`) and the kinds table.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Derived => "derived",
            Self::Mapping => "mapping",
            Self::Write => "write",
            Self::Rules => "rules",
            Self::Definitions => "definitions",
            Self::Access => "access",
        }
    }
}

/// Identifies one hash chain. Displays and parses as `<edge>/raw` or `<edge>/derived`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LogId {
    /// The edge the log belongs to.
    pub edge: EdgeId,
    /// Which of the edge's logs.
    pub kind: LogKind,
}

impl LogId {
    /// The raw log of `edge`.
    pub fn raw(edge: EdgeId) -> Self {
        Self {
            edge,
            kind: LogKind::Raw,
        }
    }

    /// The derived log of `edge`.
    pub fn derived(edge: EdgeId) -> Self {
        Self {
            edge,
            kind: LogKind::Derived,
        }
    }

    /// The mapping history log of `edge`.
    pub fn mapping(edge: EdgeId) -> Self {
        Self {
            edge,
            kind: LogKind::Mapping,
        }
    }

    /// The command audit log of `edge`.
    pub fn write(edge: EdgeId) -> Self {
        Self {
            edge,
            kind: LogKind::Write,
        }
    }

    /// The access log of `edge`.
    pub fn access(edge: EdgeId) -> Self {
        Self {
            edge,
            kind: LogKind::Access,
        }
    }

    /// The `prev_hash` of this log's first envelope.
    ///
    /// Binding genesis to the log means a chain sealed for one log fails
    /// verification as any other log, so logs cannot be swapped or spliced.
    pub fn genesis(&self) -> Hash32 {
        let mut enc = Encoder::new(GENESIS_TAG);
        self.encode(&mut enc);
        enc.finish()
    }

    /// Writes the log's canonical encoding.
    pub fn encode(&self, enc: &mut Encoder) {
        enc.text(self.edge.as_str()).u8(self.kind.code());
    }

    /// Reads a log's canonical encoding.
    ///
    /// # Errors
    /// The bytes are truncated or name an invalid edge or log kind.
    pub fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            edge: EdgeId::new(dec.text()?)?,
            kind: dec.code("log kind", LogKind::from_code)?,
        })
    }
}

impl fmt::Display for LogId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.edge, self.kind.as_str())
    }
}

impl FromStr for LogId {
    type Err = ValueError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || ValueError::InvalidLogId {
            value: s.to_owned(),
        };
        let (edge, kind) = s.split_once('/').ok_or_else(invalid)?;
        let kind = LogKind::from_name(kind).ok_or_else(invalid)?;
        Ok(Self {
            edge: EdgeId::new(edge)?,
            kind,
        })
    }
}

/// Complete attributed identity without changing an existing log's genesis or sequence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SiteRecordRef {
    /// Site sealed with the record, or the original box for pre-enrolment evidence.
    pub site: EdgeId,
    /// Immutable original evidence location.
    pub record: RecordRef,
}
impl fmt::Display for SiteRecordRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.site, self.record)
    }
}

/// Points at one record in one log. Displays as `<log>#<seq>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecordRef {
    /// The log holding the record.
    pub log: LogId,
    /// The record's id in that log.
    pub seq: SeqId,
}

impl RecordRef {
    /// Writes the reference's canonical encoding: its log, then its sequence.
    pub fn encode(&self, enc: &mut Encoder) {
        self.log.encode(enc);
        enc.u64(self.seq.get());
    }

    /// Reads a reference's canonical encoding.
    ///
    /// # Errors
    /// The bytes are truncated or hold an invalid log or a zero sequence.
    pub fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            log: LogId::decode(dec)?,
            seq: SeqId::new(dec.u64()?)?,
        })
    }
}

impl fmt::Display for RecordRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.log, self.seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(s: &str) -> EdgeId {
        EdgeId::new(s).unwrap()
    }

    #[test]
    fn edge_id_accepts_the_convention() {
        assert_eq!(edge("pbg-salts-edge01").as_str(), "pbg-salts-edge01");
        assert!(EdgeId::new("a").is_ok());
        assert!(EdgeId::new("a".repeat(64)).is_ok());
    }

    #[test]
    fn edge_id_rejects_bad_format() {
        for bad in [
            "",
            "PBG-salts-edge01",
            "pbg_salts",
            "pbg salts",
            "pbg/salts",
            "-pbg",
            "pbg-",
            "pbg.salts",
            "pbg-sälts",
        ] {
            assert!(EdgeId::new(bad).is_err(), "{bad:?} was accepted");
        }
        assert!(EdgeId::new("a".repeat(65)).is_err());
    }

    #[test]
    fn edge_id_has_no_reserved_suffix() {
        assert!(EdgeId::new("pbg-salts-derived").is_ok());
    }

    #[test]
    fn log_kind_codes_are_fixed() {
        assert_eq!(
            [
                LogKind::Raw,
                LogKind::Derived,
                LogKind::Mapping,
                LogKind::Write,
                LogKind::Rules,
                LogKind::Definitions,
                LogKind::Access
            ]
            .map(LogKind::code),
            [1, 2, 3, 4, 5, 6, 7]
        );
        for code in 0..=u8::MAX {
            if let Some(kind) = LogKind::from_code(code) {
                assert_eq!(kind.code(), code);
            }
        }
        assert_eq!(LogKind::from_code(0), None);
        assert_eq!(LogKind::from_code(8), None);
    }

    #[test]
    fn log_id_text_form_round_trips() {
        let raw = LogId::raw(edge("pbg-salts-edge01"));
        let derived = LogId::derived(edge("pbg-salts-edge01"));
        assert_eq!(raw.to_string(), "pbg-salts-edge01/raw");
        assert_eq!(derived.to_string(), "pbg-salts-edge01/derived");
        assert_eq!("pbg-salts-edge01/raw".parse::<LogId>(), Ok(raw));
        assert_eq!("pbg-salts-edge01/derived".parse::<LogId>(), Ok(derived));
    }

    #[test]
    fn log_id_text_form_rejects_bad_input() {
        for bad in [
            "pbg-salts-edge01",
            "pbg-salts-edge01/",
            "pbg-salts-edge01/Raw",
            "pbg-salts-edge01/other",
            "/raw",
            "PBG/raw",
            "a/b/raw",
        ] {
            assert!(bad.parse::<LogId>().is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn genesis_is_deterministic_and_differs_per_log() {
        let raw = LogId::raw(edge("pbg-salts-edge01"));
        let derived = LogId::derived(edge("pbg-salts-edge01"));
        let other = LogId::raw(edge("pbg-salts-edge02"));
        assert_eq!(raw.genesis(), raw.clone().genesis());
        assert_ne!(raw.genesis(), derived.genesis());
        assert_ne!(raw.genesis(), other.genesis());
        assert_ne!(raw.genesis(), Hash32::from_bytes([0; 32]));
    }

    #[test]
    fn record_ref_displays_log_and_seq() {
        let r = RecordRef {
            log: LogId::raw(edge("pbg-salts-edge01")),
            seq: SeqId::new(42).unwrap(),
        };
        assert_eq!(r.to_string(), "pbg-salts-edge01/raw#42");
    }
}
