//! Record kinds: what a sealed frame says it holds, and who may open it.
//!
//! The core seals, chains and verifies a record's bytes without opening its body. A kind is a
//! code listed in the kinds table (`config/kinds.toml`, data: code, name, owner) or a named kind
//! (frame code `NAMED`, then its name and version), which needs no central number. Only the
//! crate that owns a kind encodes and decodes its body, through [`RecordKind`].

pub mod table;

use crate::encoding::{Decoder, Encoder};
use crate::error::DecodeError;

include!(concat!(env!("OUT_DIR"), "/kinds_table.rs"));

/// A record kind as its frame names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A code listed in the kinds table, or one this build does not list.
    Code(u8),
    /// A named kind: its name and version travel in the record.
    Named(NamedKind),
}

/// Name and version of a named kind, bounded by the table's `named_max_bytes`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NamedKind {
    name: String,
    version: u32,
}

impl NamedKind {
    /// A named kind; the name is printable text of at most the table's limit.
    ///
    /// # Errors
    /// The name is empty, holds control characters, or exceeds the limit.
    pub fn new(name: impl Into<String>, version: u32) -> Result<Self, DecodeError> {
        let name = name.into();
        if name.len() > NAMED_MAX_BYTES {
            return Err(DecodeError::Oversized {
                field: "kind name",
                limit: NAMED_MAX_BYTES,
            });
        }
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err(DecodeError::UnknownCode {
                field: "kind name",
                code: NAMED,
            });
        }
        Ok(Self { name, version })
    }

    /// The kind's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The version its body was written in; its own decoder reads it or refuses it.
    pub fn version(&self) -> u32 {
        self.version
    }
}

impl Kind {
    /// The frame code: the listed code, or `NAMED` for a named kind.
    pub fn code(&self) -> u8 {
        match self {
            Kind::Code(code) => *code,
            Kind::Named(_) => NAMED,
        }
    }

    /// The built-in record type, when this is a listed code this build reads.
    pub fn record_type(&self) -> Option<crate::RecordType> {
        match self {
            Kind::Code(code) => crate::RecordType::from_code(*code),
            Kind::Named(_) => None,
        }
    }

    /// The kind's name from the table or the frame, or `None` for a code no table lists.
    pub fn name(&self) -> Option<&str> {
        match self {
            Kind::Code(code) => TABLE.iter().find(|r| r.0 == *code).map(|r| r.1),
            Kind::Named(named) => Some(named.name()),
        }
    }

    /// The logs a record of this kind may be sealed in, from the kinds table; empty for any.
    pub fn logs(&self) -> &'static [&'static str] {
        match self {
            Kind::Code(code) => TABLE.iter().find(|r| r.0 == *code).map_or(&[], |r| r.3),
            Kind::Named(_) => &[],
        }
    }

    /// How a reader shows the kind: its name, or "unknown kind N (not installed)".
    pub fn describe(&self) -> String {
        match (self, self.name()) {
            (Kind::Named(named), _) => format!("{} v{}", named.name, named.version),
            (_, Some(name)) => name.to_owned(),
            (Kind::Code(code), None) => format!("unknown kind {code} (not installed)"),
        }
    }

    /// The kind stored under `name`: its listed code, else a named kind at `version`.
    ///
    /// # Errors
    /// `name` is not a usable named kind.
    pub fn of(name: &str, version: u32) -> Result<Self, DecodeError> {
        match TABLE.iter().find(|r| r.1 == name) {
            Some(row) => Ok(Kind::Code(row.0)),
            None => NamedKind::new(name, version).map(Kind::Named),
        }
    }

    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.u8(self.code());
        if let Kind::Named(named) = self {
            enc.text(&named.name).u32(named.version);
        }
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let code = dec.u8()?;
        if code != NAMED {
            return Ok(Kind::Code(code));
        }
        let name = dec.text_within(NAMED_MAX_BYTES, "kind name")?.to_owned();
        let version = dec.u32()?;
        NamedKind::new(name, version).map(Kind::Named)
    }
}

/// The kinds table's word for a kind every log takes.
pub const ANY: &str = "any";

/// Whether a record of `kind` may be sealed in `log`, told from the table without opening it:
/// a kind that names its logs goes only there, and a log some kind names takes only the kinds
/// that name it.
///
/// # Errors
/// The kind may not be sealed in `log` (`KindNotInLog`).
pub fn belongs(kind: &Kind, log: crate::LogKind) -> Result<(), crate::ValueError> {
    let logs = kind.logs();
    if logs.contains(&ANY) {
        return Ok(());
    }
    let restricted = TABLE.iter().any(|r| r.3.contains(&log.as_str()));
    if logs.contains(&log.as_str()) || (logs.is_empty() && !restricted) {
        return Ok(());
    }
    Err(crate::ValueError::KindNotInLog {
        kind: kind.describe(),
        log: log.as_str(),
    })
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.describe())
    }
}

impl PartialEq<crate::RecordType> for Kind {
    fn eq(&self, other: &crate::RecordType) -> bool {
        self.code() == other.code() && matches!(self, Kind::Code(_))
    }
}

/// A record kind, implemented only by the crate that owns it (the table's `owner`).
pub trait RecordKind: Sized {
    /// The kinds this type is stored as: names listed in the table, or one named kind.
    const NAMES: &'static [&'static str];
    /// Version written for a named kind.
    const VERSION: u32 = 1;

    /// Whether a record of `kind` is one of this type's, told without opening it.
    fn is(kind: &Kind) -> bool {
        kind.name().is_some_and(|name| Self::NAMES.contains(&name))
    }

    /// Which of `NAMES` this value is stored as.
    fn name(&self) -> &'static str {
        Self::NAMES[0]
    }

    /// Refuses a value its owner does not seal, with the reason in words. Runs before any
    /// value is sealed through [`crate::Record::of`].
    ///
    /// # Errors
    /// The owner's reason.
    fn check(&self) -> Result<(), String> {
        Ok(())
    }

    /// Writes the body.
    fn encode_body(&self, enc: &mut Encoder);

    /// Reads a body stored as `name` at `version`; an older version is read or refused here.
    ///
    /// # Errors
    /// The body is malformed or its version is not readable.
    fn decode_body(name: &str, version: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError>;

    /// What a delivery host needs before it hands this type's records to a sink; `None` when
    /// every sink takes them.
    const GATE: Option<DeliveryGate> = None;

    /// Whether a record of this type stays in force until the next of its kind (a context set):
    /// a reader that resumes after it is handed the newest one sealed before where it resumes,
    /// so what it writes from there reads as it would have read in one pass.
    const IN_FORCE: bool = false;

    /// The kind this value is sealed as.
    ///
    /// # Errors
    /// The name is neither listed nor a usable named kind.
    fn kind(&self) -> Result<Kind, DecodeError> {
        Kind::of(self.name(), Self::VERSION)
    }
}

/// The crate that owns some kinds, passed to a reader by the composition root: it tells where a
/// body of its kinds ends, so a log sealed with the site after the body reads back exactly.
pub trait KindOwner: Send + Sync {
    /// Whether this owner reads `kind`.
    fn owns(&self, kind: &Kind) -> bool;

    /// Bytes the body of `kind` at the start of `bytes` takes.
    ///
    /// # Errors
    /// `bytes` does not start with a body of `kind`.
    fn body_len(&self, kind: &Kind, bytes: &[u8]) -> Result<usize, DecodeError>;

    /// What a delivery host needs before it hands these kinds to a sink, as data.
    fn gate(&self) -> Option<DeliveryGate> {
        None
    }

    /// The logs these kinds are listed for in the kinds table (empty when none is named).
    fn logs(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Whether these kinds stay in force until the next of their kind ([`RecordKind::IN_FORCE`]).
    fn in_force(&self) -> bool {
        false
    }
}

/// What a delivery host needs before it hands a kind to a sink, given by the kind's owner: the
/// host never names a feature, it reads this from the owners it is passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryGate {
    /// The sink capability that must be declared, by its manifest name (for example "rules").
    pub capability: &'static str,
    /// The version label a sink declaring the capability must speak.
    pub label: &'static str,
    /// The version of that label this build writes.
    pub version: &'static str,
    /// What the host does with the record when the sink does not declare the capability.
    pub undeclared: Undeclared,
    /// Whether the sink's output of these records depends on its package data and settings,
    /// so the host keeps a revision of them.
    pub revisioned: bool,
}

/// What a delivery host does with a gated record for a sink that does not declare its capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undeclared {
    /// The delivery is refused, and a log that holds only such kinds is not opened.
    Refuse,
    /// The record is withheld from that sink; the records around it are delivered.
    Withhold,
}

/// The owners a composition root passes to its log readers, built once per process.
pub type KindOwners = std::sync::Arc<Vec<Box<dyn KindOwner>>>;

/// The owner of `T`'s kinds, as a reader takes it.
pub fn owner<T: RecordKind + 'static>() -> Box<dyn KindOwner> {
    Box::new(Owner::<T>(std::marker::PhantomData))
}

struct Owner<T>(std::marker::PhantomData<fn() -> T>);

impl<T: RecordKind> KindOwner for Owner<T> {
    fn owns(&self, kind: &Kind) -> bool {
        T::is(kind)
    }

    fn body_len(&self, kind: &Kind, bytes: &[u8]) -> Result<usize, DecodeError> {
        let version = match kind {
            Kind::Named(named) => named.version(),
            Kind::Code(_) => T::VERSION,
        };
        let mut dec = Decoder::new(bytes);
        T::decode_body(kind.name().unwrap_or_default(), version, &mut dec)?;
        Ok(dec.position())
    }

    fn gate(&self) -> Option<DeliveryGate> {
        T::GATE
    }

    fn in_force(&self) -> bool {
        T::IN_FORCE
    }

    fn logs(&self) -> Vec<&'static str> {
        let mut logs: Vec<&'static str> = TABLE
            .iter()
            .filter(|row| T::NAMES.contains(&row.1))
            .flat_map(|row| row.3.iter().copied())
            .collect();
        logs.sort_unstable();
        logs.dedup();
        logs
    }
}

/// A record kind with one listed name, encoded and decoded by the type's own `encode` and
/// `decode`; used by the crate that owns the kind.
#[macro_export]
macro_rules! record_kind {
    ($ty:ty, $name:literal) => {
        impl $crate::kinds::RecordKind for $ty {
            const NAMES: &'static [&'static str] = &[$name];
            fn encode_body(&self, enc: &mut $crate::Encoder) {
                self.encode(enc);
            }
            fn decode_body(
                _: &str,
                _: u32,
                dec: &mut $crate::Decoder<'_>,
            ) -> Result<Self, $crate::DecodeError> {
                Self::decode(dec)
            }
        }
    };
}
