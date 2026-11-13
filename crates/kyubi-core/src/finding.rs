//! Finding devices, beside the source contract and separate from its Read path.
//! A reader package may declare how it listens and how it asks; whatever is found
//! is a proposal for a person. Nothing here connects, approves or knows a protocol.
use crate::adapter_source::SourceFailure;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

/// Child-environment flag that starts a package in its finding exchange instead of
/// its source exchange. A package that ignores it finds nothing.
pub const FINDING_ENV: &str = "KYUBI_FINDING";
/// Fixed finding-exchange representation version, independent of package versions.
pub const FINDING_VERSION: u32 = 1;
/// Longest plain-words text a package or file may contribute to one proposal field.
pub const TEXT_BYTES: usize = 512;

fn plain(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= TEXT_BYTES && !text.chars().any(char::is_control)
}

/// One way of finding, described by the package in plain words for the person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Way {
    /// What exactly happens, e.g. which single read-only question is asked.
    pub how: String,
}

/// Package-declared finding capability. Absent ways are not offered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingDeclaration {
    /// Receiving announcements devices already send; never answering them.
    #[serde(default)]
    pub listen: Option<Way>,
    /// One gentle read-only question to one address.
    #[serde(default)]
    pub ask: Option<Way>,
}
impl FindingDeclaration {
    /// Refuse empty, oversized or control-character descriptions.
    pub fn validate(&self) -> Result<(), String> {
        for way in [&self.listen, &self.ask].into_iter().flatten() {
            if !plain(&way.how) {
                return Err("A finding way needs a short plain description".into());
            }
        }
        Ok(())
    }
}

/// What one device said, as reported by the package that heard or asked it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// Network address of the device; never a port list.
    pub address: IpAddr,
    /// What answered or was heard, in the package's plain words.
    pub what: String,
    /// Why this reader fits the device.
    pub fits: String,
}
impl Answer {
    /// Refuse empty, oversized or control-character text.
    pub fn validate(&self) -> Result<(), String> {
        if !plain(&self.what) || !plain(&self.fits) {
            return Err("A finding answer needs short plain text".into());
        }
        Ok(())
    }
}

/// Host request in the finding exchange; there is no write or connect operation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FindOperation {
    /// Report the declared ways.
    Declare {},
    /// Receive announcements for a bounded window; send nothing.
    Listen {
        /// Window length, milliseconds, from approved policy.
        window_ms: u64,
        /// Most answers returned.
        limit: usize,
    },
    /// Ask exactly one address one read-only question.
    Ask {
        /// The single address; the host has already checked range and never-ask.
        address: IpAddr,
        /// Longest wait for the answer, milliseconds.
        wait_ms: u64,
    },
}
/// One correlated finding request.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindRequest {
    /// Fixed representation version.
    pub version: u32,
    /// Increasing correlation, starting at one.
    pub request_id: u64,
    /// Exactly one operation.
    pub operation: FindOperation,
}
/// Package result in the finding exchange.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FindResult {
    /// Declared ways.
    Declared {
        /// Package declaration.
        declaration: FindingDeclaration,
    },
    /// Announcements received during the window.
    Heard {
        /// Bounded answers.
        answers: Vec<Answer>,
    },
    /// Result of one question; None means no answer within the wait.
    Answered {
        /// The answer, if any.
        answer: Option<Answer>,
    },
    /// Fixed failure class.
    Failed {
        /// Reason.
        reason: SourceFailure,
    },
}
/// One correlated finding reply.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindReply {
    /// Fixed representation version.
    pub version: u32,
    /// Must match the request.
    pub request_id: u64,
    /// Result.
    pub result: FindResult,
}

/// The small capability a reader implements (package side) or proxies (host side).
#[async_trait]
pub trait Finder: Send {
    /// Declared ways; an empty declaration finds nothing.
    async fn declare(&mut self) -> Result<FindingDeclaration, SourceFailure>;
    /// Receive announcements for a bounded window without sending anything.
    async fn listen(&mut self, window_ms: u64, limit: usize) -> Result<Vec<Answer>, SourceFailure>;
    /// Ask one address one read-only question; never retried by the caller.
    async fn ask(&mut self, address: IpAddr, wait_ms: u64)
    -> Result<Option<Answer>, SourceFailure>;
}

/// How a device was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HowFound {
    /// From a file the site already had; nothing was sent.
    File,
    /// Heard announcing itself; nothing was sent.
    Heard,
    /// Answered one approved question.
    Asked,
}
impl HowFound {
    /// Plain word for people.
    pub fn word(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Heard => "heard",
            Self::Asked => "asked",
        }
    }
}

/// One finding observation before it is merged into a proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Device address.
    pub address: IpAddr,
    /// How it was found.
    pub how: HowFound,
    /// What answered, was heard, or the file row said.
    pub what: String,
    /// Installed reader that heard or asked it, with why it fits.
    pub reader: Option<(String, String)>,
    /// Evidence label: a file and its hash, a listening window, a question number.
    pub evidence: String,
    /// Local time, milliseconds.
    pub at_ms: i64,
}

/// The confirmed device a proposal most resembles, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resemblance {
    /// Confirmed device (connection) identity.
    pub device: String,
    /// Plain reason.
    pub reason: String,
}

/// A device a person may connect. It never becomes a source by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// Device address; one proposal per address.
    pub address: IpAddr,
    /// Latest text per way it was found.
    pub what: BTreeMap<HowFound, String>,
    /// Readers that fit, with why.
    pub readers: BTreeMap<String, String>,
    /// Evidence labels, bounded by the caller's policy.
    pub evidence: BTreeSet<String>,
    /// Confirmed device it most resembles.
    #[serde(default)]
    pub resembles: Option<Resemblance>,
    /// First seen, milliseconds.
    pub first_ms: i64,
    /// Last seen, milliseconds.
    pub last_ms: i64,
    /// Times seen.
    pub seen: u64,
    /// Set when an asked device stops answering; the proposal is kept.
    #[serde(default)]
    pub silent_since_ms: Option<i64>,
}

/// A confirmed device: an existing connection a person set up.
#[derive(Clone, Debug)]
pub struct Confirmed {
    /// Connection identity.
    pub device: String,
    /// Installed reader package identity.
    pub reader: String,
    /// The connection's setting values, compared as opaque text.
    pub values: Vec<String>,
}

/// Result of merging one observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merge {
    /// A new proposal.
    New,
    /// Seen again; still one proposal.
    Again,
}

/// All proposals, keyed by address. Entries are flagged, never removed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    /// Proposals in address order.
    pub proposals: BTreeMap<IpAddr, Proposal>,
}
impl Book {
    /// Merge one observation; seen twice is one proposal. `limit` bounds proposals and
    /// evidence labels per proposal, from policy data.
    pub fn record(&mut self, found: Found, limit: usize) -> Result<Merge, String> {
        if !plain(&found.what) || !plain(&found.evidence) {
            return Err("Finding text must be short plain words".into());
        }
        if let Some((reader, why)) = &found.reader
            && (!plain(reader) || !plain(why))
        {
            return Err("Finding reader text must be short plain words".into());
        }
        let merge = if self.proposals.contains_key(&found.address) {
            Merge::Again
        } else if self.proposals.len() >= limit {
            return Err("Proposal limit reached; existing proposals are kept".into());
        } else {
            Merge::New
        };
        let proposal = self
            .proposals
            .entry(found.address)
            .or_insert_with(|| Proposal {
                address: found.address,
                what: BTreeMap::new(),
                readers: BTreeMap::new(),
                evidence: BTreeSet::new(),
                resembles: None,
                first_ms: found.at_ms,
                last_ms: found.at_ms,
                seen: 0,
                silent_since_ms: None,
            });
        proposal.what.insert(found.how, found.what);
        if let Some((reader, why)) = found.reader {
            proposal.readers.insert(reader, why);
        }
        if proposal.evidence.len() < limit {
            proposal.evidence.insert(found.evidence);
        }
        proposal.last_ms = proposal.last_ms.max(found.at_ms);
        proposal.seen = proposal.seen.saturating_add(1);
        if found.how == HowFound::Asked {
            proposal.silent_since_ms = None;
        }
        Ok(merge)
    }
    /// An asked device gave no answer: flag it, keep it. Unknown or never-asked
    /// addresses are not flagged, because silence proves nothing about them.
    pub fn silent(&mut self, address: IpAddr, at_ms: i64) -> bool {
        match self.proposals.get_mut(&address) {
            Some(p) if p.what.contains_key(&HowFound::Asked) => {
                p.silent_since_ms.get_or_insert(at_ms);
                true
            }
            _ => false,
        }
    }
    /// Refresh every proposal's nearest confirmed device.
    pub fn resemble(&mut self, confirmed: &[Confirmed]) {
        for proposal in self.proposals.values_mut() {
            proposal.resembles = resembles(proposal, confirmed);
        }
    }
}

/// The confirmed device a proposal most resembles: the connection whose settings
/// name this address, else one read by the same reader. Setting values are opaque.
pub fn resembles(proposal: &Proposal, confirmed: &[Confirmed]) -> Option<Resemblance> {
    let address = proposal.address.to_string();
    let names = |value: &str| {
        value == address
            || value.starts_with(&format!("{address}:"))
            || value.starts_with(&format!("[{address}]:"))
    };
    let mut sorted: Vec<_> = confirmed.iter().collect();
    sorted.sort_by(|a, b| a.device.cmp(&b.device));
    if let Some(device) = sorted.iter().find(|c| c.values.iter().any(|v| names(v))) {
        return Some(Resemblance {
            device: device.device.clone(),
            reason: format!("already connected as {}", device.device),
        });
    }
    sorted
        .iter()
        .find(|c| proposal.readers.contains_key(&c.reader))
        .map(|device| Resemblance {
            device: device.device.clone(),
            reason: format!(
                "answers the same reader ({}) as {}",
                device.reader, device.device
            ),
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn found(address: &str, how: HowFound, at_ms: i64) -> Found {
        Found {
            address: address.parse().unwrap(),
            how,
            what: "device".into(),
            reader: (how != HowFound::File).then(|| ("reader".into(), "greets".into())),
            evidence: format!("{} {at_ms}", how.word()),
            at_ms,
        }
    }
    #[test]
    fn seen_twice_is_one_proposal_and_silence_flags_without_removing() {
        let mut book = Book::default();
        assert_eq!(
            book.record(found("10.0.0.2", HowFound::Asked, 1), 8)
                .unwrap(),
            Merge::New
        );
        assert_eq!(
            book.record(found("10.0.0.2", HowFound::Asked, 2), 8)
                .unwrap(),
            Merge::Again
        );
        assert_eq!(
            book.record(found("10.0.0.2", HowFound::File, 3), 8)
                .unwrap(),
            Merge::Again
        );
        assert_eq!(book.proposals.len(), 1);
        let address = "10.0.0.2".parse().unwrap();
        assert_eq!(book.proposals[&address].seen, 3);
        assert!(book.silent(address, 9));
        assert_eq!(book.proposals[&address].silent_since_ms, Some(9));
        assert!(!book.silent("10.0.0.3".parse().unwrap(), 9));
        assert_eq!(book.proposals.len(), 1);
        book.record(found("10.0.0.2", HowFound::Asked, 10), 8)
            .unwrap();
        assert_eq!(book.proposals[&address].silent_since_ms, None);
    }
    #[test]
    fn a_file_only_device_is_never_flagged_silent_and_limit_keeps_existing() {
        let mut book = Book::default();
        book.record(found("10.0.0.6", HowFound::File, 1), 1)
            .unwrap();
        assert!(!book.silent("10.0.0.6".parse().unwrap(), 2));
        assert!(
            book.record(found("10.0.0.7", HowFound::File, 1), 1)
                .is_err()
        );
        assert_eq!(book.proposals.len(), 1);
    }
    #[test]
    fn resemblance_prefers_the_connection_naming_the_address() {
        let mut book = Book::default();
        book.record(found("10.0.0.2", HowFound::Asked, 1), 8)
            .unwrap();
        book.record(found("10.0.0.9", HowFound::Asked, 1), 8)
            .unwrap();
        book.resemble(&[
            Confirmed {
                device: "line2".into(),
                reader: "reader".into(),
                values: vec!["10.0.0.7:1".into()],
            },
            Confirmed {
                device: "press".into(),
                reader: "other".into(),
                values: vec!["10.0.0.9:1".into()],
            },
        ]);
        let get = |a: &str| {
            book.proposals[&a.parse().unwrap()]
                .resembles
                .clone()
                .unwrap()
        };
        assert_eq!(get("10.0.0.2").device, "line2");
        assert!(get("10.0.0.2").reason.contains("same reader"));
        assert_eq!(get("10.0.0.9").reason, "already connected as press");
    }
}
