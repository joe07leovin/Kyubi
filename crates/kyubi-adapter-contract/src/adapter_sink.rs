//! Installed delivery contract. Packages receive sealed evidence, never a log writer.
use crate::connection_setup::SetupDraft;
use kyubi_core::{Envelope, LogId, SeqId};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
};

/// Immutable contract name, independent of deployment settings.
pub const CONTRACT: &str = "sink-v1";
/// Immutable frame representation version.
pub const VERSION: u32 = 1;
/// Stable logical destination identity supplied by composition, never source input.
pub const DESTINATION_ID_ENV: &str = "KYUBI_DESTINATION_ID";
/// The site's name as its signed set-up gave it ("Porto Plant"), for readable rows; absent when
/// no name was signed. Never an identity: records stay sealed under the box's site id.
pub const SITE_NAME_ENV: &str = "KYUBI_SITE_NAME";
/// The site's signed name the host gives an output (`SITE_NAME_ENV`); `None` when not named.
#[must_use]
pub fn site_name() -> Option<String> {
    std::env::var(SITE_NAME_ENV)
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// Mandatory small capability set for the sealed delivery contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Adapter-owned settings validation, without evidence delivery.
    Validate,
    /// Ordered sealed evidence delivery and explicit destination confirmation.
    Deliver,
    /// Neutral temporal context carried in the same sealed stream.
    Context,
    /// Independently sealed rules evidence with its own bookmark.
    Rules,
    /// Takes the host's in-flight window with each delivery, in place of its own number.
    Window,
    /// Describes its own target (tables and columns, classes and attributes) when asked, so
    /// the host can check the output's mapping contract before each batch, and takes the
    /// contract's name (`output@version`) with each delivery.
    Describe,
    /// Reads back, bounded and read-only, what actually landed at its target ("What arrived").
    Arrived,
    /// Writes from the signed contract's lines (central part to output field) sent with each
    /// delivery, in place of its layout's own field choice.
    Mapped,
    /// Renders, without sending, what a delivery under given lines would send for given
    /// records ("Will send"): the same renderer the delivery uses, each piece of text marked
    /// with the output field that produced it.
    Preview,
}
/// Manifest-owned delivery declaration, independent of source capabilities.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    /// Exact implemented delivery capabilities; no command authority exists.
    pub capabilities: std::collections::BTreeSet<Capability>,
    /// Package-selected operating budgets.
    pub policy: DeliveryPolicy,
}
impl Declaration {
    /// Refuse an incomplete or unsupported mandatory contract.
    ///
    /// # Errors
    /// The contract version or capability declaration is unsupported.
    pub fn validate(&self) -> Result<(), &'static str> {
        if ![Capability::Validate, Capability::Deliver]
            .iter()
            .all(|c| self.capabilities.contains(c))
        {
            return Err("incomplete delivery capability declaration");
        }
        Ok(())
    }
}

/// Package-owned delivery settings, bounded by the captured host policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryPolicy {
    /// Records in the first batch; the host adjusts it from there (the host ceiling caps it).
    pub batch_records: NonZeroUsize,
    /// Maximum encoded request including framing.
    pub request_bytes: NonZeroUsize,
    /// Maximum encoded response including framing.
    pub response_bytes: NonZeroUsize,
    /// Unconfirmed destination messages at the start; the host adjusts it from there.
    pub in_flight: NonZeroUsize,
    /// Destination confirmation deadline in milliseconds.
    pub ack_timeout_ms: NonZeroU64,
    /// Delay between failed attempts, in milliseconds.
    pub retry_ms: NonZeroU64,
    /// Poll delay at the current sealed head, in milliseconds.
    pub idle_ms: NonZeroU64,
    /// Parser structural nesting budget.
    pub json_depth: NonZeroUsize,
    /// An ordered destination keeps an exact copy of the sealed chain, so a record it never
    /// accepts cannot be skipped: the first refusal stops it and nothing after it is sent.
    /// Absent means false: refused records are set aside and delivery moves past them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ordered: bool,
}
impl DeliveryPolicy {
    /// Reject a package that exceeds any operator-owned ceiling.
    ///
    /// # Errors
    /// A delivery budget exceeds the supplied ceiling.
    pub fn within(&self, ceiling: &Self) -> Result<(), &'static str> {
        if self.batch_records > ceiling.batch_records
            || self.request_bytes > ceiling.request_bytes
            || self.response_bytes > ceiling.response_bytes
            || self.in_flight > ceiling.in_flight
            || self.ack_timeout_ms > ceiling.ack_timeout_ms
            || self.retry_ms > ceiling.retry_ms
            || self.idle_ms > ceiling.idle_ms
            || self.json_depth > ceiling.json_depth
        {
            return Err("delivery policy exceeds host ceiling");
        }
        Ok(())
    }
}

/// Approved context; each package interprets only fields it supports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingRow {
    /// Canonical channel identity, independent of destination naming.
    pub channel: String,
    /// Named, neutral schema fields; no protocol-owned structure in the host.
    pub fields: BTreeMap<String, String>,
}

/// Mapping field holding the channel's measure as JSON: its permanent number, and the label in the
/// output's language with its fallback source (`kyubi_context_contract::ConceptLabel`). Outputs
/// store the number with readings and keep the label apart.
pub const MEASURE_LABEL: &str = "measure_label";

/// Mapping field holding when the channel's measure label took effect, in milliseconds since the
/// Unix epoch: the signed time of the site's decision that worded it, 0 when the dictionary's own
/// label has been in effect from the start. An output dates the label by it, never by its clock.
pub const MEASURE_LABEL_SINCE: &str = "measure_label_since_ms";

impl MappingRow {
    /// Decode the neutral canonical identity without interpreting a native address.
    ///
    /// # Errors
    /// The channel text is not exactly one hexadecimal hash.
    pub fn channel_id(&self) -> Result<kyubi_core::ChannelId, kyubi_core::ValueError> {
        self.channel.parse().map(kyubi_core::ChannelId::from_hash)
    }
}

/// Exactly one ordered request, correlated across the private process pipe.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Fixed contract version.
    pub version: u32,
    /// Strictly increasing correlation identity.
    pub request_id: u64,
    /// Requested operation; no device-write operation exists.
    pub operation: Operation,
}
/// Small delivery capability surface. Secret values are private Open side data.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Inspect the opened destination's actual version evidence.
    PeerVersions {},
    /// Validate settings without sending evidence or changing a position.
    Validate {
        /// Exact package settings.
        settings: SetupDraft,
    },
    /// Open one destination for one log and approved mapping revision.
    Open {
        /// Source log identity.
        log: String,
        /// Captured settings.
        settings: SetupDraft,
        /// Approved contextual mappings.
        mappings: Vec<MappingRow>,
    },
    /// Exact sealed envelope bytes, in increasing sequence order.
    Deliver {
        /// Bounded batch; no mutable WAL handle crosses this boundary.
        envelopes: Vec<Vec<u8>>,
        /// Unconfirmed messages to keep on the wire, sent only to a package that declares
        /// [`Capability::Window`]; it stays within the package's own native limit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<NonZeroUsize>,
        /// Envelopes in the batch sealed before open records whose site may follow the body;
        /// absent when there are none. A package that reads envelope bytes itself may ignore it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        old_layouts: Vec<OldLayout>,
        /// Envelopes in the batch the host opened at rest for this authorised output: the inner
        /// record beside the sealed (encrypted) bytes, which stay the evidence. Absent when
        /// none; a package that ignores it sees the sealed records only.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        opened: Vec<Opened>,
        /// The mapping contract this batch is delivered under (`output@version`), sent only to
        /// a package that declares [`Capability::Describe`] or [`Capability::Mapped`]; absent
        /// when none is signed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contract: Option<String>,
        /// The contract's lines (central part to output field), sent only to a package that
        /// declares [`Capability::Mapped`] so it writes from them; empty when no contract is
        /// signed (the layout applies).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lines: Vec<MappedLine>,
        /// Sent with the first batch after the package opens: the newest record sealed before
        /// the batch whose kind stays in force until the next of its kind (a context set), as
        /// the host passes envelopes ([`in_force_wire`]), so a package that resumes mid-log
        /// reads the batch as it would have in one pass. Absent when none is sealed before it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        in_force: Option<Vec<u8>>,
    },
    /// Describe the opened target the way it describes itself (sent only to a package that
    /// declares [`Capability::Describe`]); nothing is delivered.
    Describe {
        /// The containers to describe (tables, classes): the ones the output's contract maps.
        /// Bounded by the request budget; the reply names their fields only.
        only: Vec<String>,
        /// The map's lines, so a package whose physical shape differs from the map's logical
        /// fields (entity tables, derived columns) answers per logical field: it alone knows
        /// where each lands. Empty from a host that sends none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lines: Vec<MappedLine>,
    },
    /// Read back what landed at the target, newest first (sent only to a package that
    /// declares [`Capability::Arrived`]); nothing is delivered or changed.
    Arrived {
        /// At most this many items; the host bounds it by its own settings.
        limit: NonZeroUsize,
        /// The page token a previous answer gave; absent for the newest page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    /// Render what a delivery under `lines` would send for `envelopes`, without sending or
    /// changing anything (sent only to a package that declares [`Capability::Preview`]).
    Preview {
        /// A few recent sealed envelopes, bounded by the request budget.
        envelopes: Vec<Vec<u8>>,
        /// As on [`Operation::Deliver`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        old_layouts: Vec<OldLayout>,
        /// As on [`Operation::Deliver`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        opened: Vec<Opened>,
        /// The lines to render under (signed or not yet signed).
        lines: Vec<MappedLine>,
        /// At most this many items in the answer.
        limit: NonZeroUsize,
    },
    /// Maintain destination sessions and rebirth obligations while the sealed head is idle.
    Maintain {},
    /// Release resources before reporting closure.
    Close {},
}
/// Destination confirmation, never a local queue acceptance receipt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    /// Actual far-side versions; missing announcements remain explicit unknowns.
    PeerVersions {
        /// One entry per manifest version label.
        versions: Vec<crate::adapter_versions::PeerVersion>,
    },
    /// Validated settings.
    Valid {},
    /// Destination session opened.
    Opened {},
    /// All records through this sequence have been confirmed by the destination.
    Delivered {
        /// Last contiguous confirmed sequence.
        through: u64,
        /// The in-flight window the package actually used, when the host sent one: never
        /// more than its own native limit. Absent from a package without the capability.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<NonZeroUsize>,
        /// What the confirmed records were written without (values written as no value), as
        /// one count and the first loss, whatever the batch size. Absent when nothing was lost,
        /// and from a package that does not count its losses.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lost: Option<Lost>,
    },
    /// The destination will never accept the record `at`. Every record of the batch
    /// before it was confirmed; nothing after it was sent. A package says this only
    /// when retrying cannot help; anything it is unsure of stays a failure (try again).
    Refused {
        /// Sequence of the record the destination never accepts.
        at: u64,
        /// One plain, credential-redacted line naming the destination's cause.
        reason: String,
    },
    /// The opened target as it describes itself: every field it has, by name, with its own
    /// type name. Bounded by the reply budget.
    Described {
        /// Fields, named the way the output's edge schema names them (`table.column`).
        fields: Vec<DescribedField>,
    },
    /// What landed at the target, newest first, bounded by the request's limit.
    Arrived {
        /// One line per row or payload, as the target holds it.
        items: Vec<ArrivedItem>,
        /// The token for the next older page; absent at the end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    /// What a delivery would send, rendered by the delivering code; nothing was sent.
    Previewed {
        /// One item per request, row, line or message, at most the request's limit.
        items: Vec<PreviewItem>,
        /// Items the records would make beyond the limit.
        #[serde(default)]
        more: u64,
    },
    /// Session maintenance completed; this never advances delivery progress.
    Maintained {},
    /// Resources released.
    Closed {},
    /// Fixed failure category; vendor diagnostics and credentials never cross the pipe.
    Failed {},
    /// Credential-redacted package failure, bounded by the reply budget.
    Rejected {
        /// One plain line owned by the destination adapter.
        reason: String,
    },
}
/// The values a delivery wrote as no value (a non-finite number where the target has none, a
/// text the target cannot hold, a context path that does not resolve): how many, and the first,
/// by its record, field and reason. Bounded whatever the batch size: one count and one loss.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lost {
    /// Values written as no value in the confirmed records.
    pub values: u64,
    /// Sequence of the record of the first.
    pub at: u64,
    /// The output field of the first, named the way the edge schema names it.
    pub field: String,
    /// Why the first was written as no value.
    pub reason: String,
}
impl Lost {
    /// One value lost.
    #[must_use]
    pub fn one(at: SeqId, field: &str, reason: &str) -> Self {
        Self {
            values: 1,
            at: at.get(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        }
    }
    /// `later` was lost after this: counted, and this stays the first.
    pub fn add(&mut self, later: &Self) {
        self.values = self.values.saturating_add(later.values);
    }
    /// The first loss as one plain line, with no control character and at most `bytes` bytes
    /// (cut on a character boundary): what status and the log show of it.
    #[must_use]
    pub fn cause(&self, bytes: usize) -> String {
        let line: String = format!("record {}, {}: {}", self.at, self.field, self.reason)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if line.len() <= bytes {
            return line;
        }
        let mut end = bytes;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line[..end].to_owned()
    }
}
/// One line of a signed mapping contract, as a package receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappedLine {
    /// The central part (`value`, `signal`, `site`, ...).
    pub part: String,
    /// The output field it lands in, named the way the edge schema names it.
    pub field: String,
    /// For a target Kyubi makes itself: the field is written to the column the package's own
    /// layout gives its part, as the edge schema says (the layout is the one drawing of the
    /// table). False: the column is named after the field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layout_column: bool,
}
/// One row or payload that landed, read back from the target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivedItem {
    /// Where it is (`readings`, a topic).
    pub place: String,
    /// The row or payload as the target holds it, as text (bounded by the reply budget).
    pub text: String,
}
/// One request, row, line or message a delivery would send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewItem {
    /// Where it would go (a table, a path, a topic), secrets masked.
    pub place: String,
    /// Its text in order; each piece names the output field that produced it, if one did.
    pub pieces: Vec<PreviewPiece>,
}
/// A piece of a rendered item's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewPiece {
    /// This slice of the package's rendered output; the pieces joined in order give the whole item.
    pub text: String,
    /// The output field (a line's `field`) that produced it; absent for framing text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The value alone, when the piece is a field's value (its example on the map).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}
/// One field of a target as the target describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DescribedField {
    /// The field, named the way the edge schema names it (`table.column`, `Class.attribute`).
    pub name: String,
    /// The target's own type name (`double precision`, `reference`); empty when the target
    /// has none to give (see `source`).
    pub native: String,
    /// Where this answer comes from: the target itself, Kyubi's own writer when the target
    /// cannot describe itself, or "created by the first write" on a target that keeps no
    /// schema before data arrives (docs/designs/output-map-gate.md, describe).
    #[serde(default, skip_serializing_if = "DescribedSource::is_target")]
    pub source: DescribedSource,
}

impl DescribedField {
    /// A field the target itself describes, with its own type name.
    #[must_use]
    pub fn target(name: impl Into<String>, native: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            native: native.into(),
            source: DescribedSource::Target,
        }
    }

    /// A field this output's own writer makes, on a target that cannot describe itself.
    #[must_use]
    pub fn self_made(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            native: String::new(),
            source: DescribedSource::SelfMade,
        }
    }

    /// A field a schema-on-write target does not hold yet: the first write creates it.
    #[must_use]
    pub fn created(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            native: String::new(),
            source: DescribedSource::Created,
        }
    }
}

/// The lines a package answers "describe yourself" for: each mapped field of the asked
/// containers (`only`), and each outside any container (`time`, `point`): the host asks the
/// target only about containers, yet checks every line, so a package answers those itself,
/// where its writer really writes them. Table-name lines (`table:`, `renamed:`) are no fields.
pub fn asked<'a>(
    lines: &'a [MappedLine],
    only: &'a [String],
) -> impl Iterator<Item = &'a MappedLine> + 'a {
    lines
        .iter()
        .filter(|l| !l.part.starts_with("table:") && !l.part.starts_with("renamed:"))
        .filter(move |l| match l.field.split_once('.') {
            None => true,
            Some((container, _)) => only.iter().any(|o| o == container),
        })
}

/// Where a described field's answer comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DescribedSource {
    /// The target described it: checked against the contract, type included.
    #[default]
    Target,
    /// Kyubi's own writer makes it and the target cannot describe itself: it passes the
    /// check and is shown as unchecked, never as "takes everything".
    SelfMade,
    /// The target keeps no schema before data arrives (schema on write): the field does not
    /// exist yet and the first write creates it, so it is not "gone".
    Created,
}

impl DescribedSource {
    /// Whether the target itself gave this answer.
    #[must_use]
    pub fn is_target(&self) -> bool {
        matches!(self, Self::Target)
    }
}
/// Correlated package reply.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// Fixed contract version.
    pub version: u32,
    /// Exact matching request identity.
    pub request_id: u64,
    /// Destination result.
    pub outcome: Outcome,
}
/// Decode and admit an ordered contiguous batch without changing sealed bytes.
///
/// # Errors
/// The batch is empty or over budget, contains an invalid envelope, or is not one contiguous sealed chain.
pub fn decode_batch(
    bytes: &[Vec<u8>],
    policy: &DeliveryPolicy,
) -> Result<Vec<Envelope>, &'static str> {
    if bytes.len() > policy.batch_records.get() {
        return Err("invalid delivery batch size");
    }
    decode_chain(bytes)
}
/// An envelope in a delivery batch sealed before open records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OldLayout {
    /// Its place in the batch.
    pub index: usize,
    /// Bytes of its record (kind and body) when its site follows the body; `None` when the
    /// host could not tell, so its site is unknown.
    pub record_len: Option<u32>,
}

/// The inner record of an envelope encrypted at rest, opened by the host for an output; the
/// package never holds a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opened {
    /// Its place in the batch.
    pub index: usize,
    /// The inner record's canonical bytes (kind and body).
    pub record: Vec<u8>,
}

/// Whether the host opened this envelope at rest: its record is not the one it stores.
pub fn is_opened(envelope: &Envelope) -> bool {
    Envelope::kind_of(&envelope.to_bytes()).is_ok_and(|stored| stored != envelope.kind())
}

/// An envelope as the host passes it to a delivery inside the engine: its wire bytes, and for
/// one opened at rest, the inner record before them, so an output can read what was sealed.
pub fn host_wire(envelope: &Envelope) -> Vec<u8> {
    let wire = envelope.to_wire();
    if wire.first() != Some(&2) || !is_opened(envelope) {
        return wire;
    }
    let record = envelope.record().to_bytes();
    let mut out = Vec::with_capacity(5 + record.len() + wire.len());
    // Layout 3: an opened envelope, its inner record before the wire bytes.
    out.push(3);
    out.extend_from_slice(
        &u32::try_from(record.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(&record);
    out.extend_from_slice(&wire);
    out
}

fn from_host_wire(bytes: &[u8]) -> Result<Envelope, &'static str> {
    const INVALID: &str = "invalid sealed envelope";
    if bytes.first() != Some(&3) {
        return Envelope::from_wire(bytes).map_err(|_| INVALID);
    }
    let len = bytes.get(1..5).ok_or(INVALID)?;
    let len = usize::try_from(u32::from_be_bytes([len[0], len[1], len[2], len[3]]))
        .map_err(|_| INVALID)?;
    let end = 5usize.checked_add(len).ok_or(INVALID)?;
    let record =
        kyubi_core::Record::from_bytes(bytes.get(5..end).ok_or(INVALID)?).map_err(|_| INVALID)?;
    let sealed = Envelope::from_wire(bytes.get(end..).ok_or(INVALID)?).map_err(|_| INVALID)?;
    kyubi_observation_contract::validate(&record).map_err(|_| "invalid observation evidence")?;
    Ok(sealed.opened(record))
}

/// A record in force as [`Operation::Deliver`]'s `in_force` carries it: the bytes the host
/// passes any envelope as (its inner record too, when the host opened it at rest).
pub fn in_force_wire(envelope: &Envelope) -> Vec<u8> {
    host_wire(envelope)
}

/// The record in force a delivery carries ([`in_force_wire`]).
///
/// # Errors
/// The bytes are not a sealed envelope, or an opened record in them does not read.
pub fn decode_in_force(bytes: &[u8]) -> Result<Envelope, &'static str> {
    from_host_wire(bytes)
}

/// The opened records of a batch, for [`Operation::Deliver`]'s `opened`.
pub fn opened_of(envelopes: &[Envelope]) -> Vec<Opened> {
    envelopes
        .iter()
        .enumerate()
        .filter(|(_, e)| is_opened(e))
        .map(|(index, e)| Opened {
            index,
            record: e.record().to_bytes(),
        })
        .collect()
}

/// A decoded batch with the host's opened records in place; the sealed bytes stay as they are.
///
/// # Errors
/// An opened record names no envelope of the batch, or does not decode.
pub fn with_opened(
    mut envelopes: Vec<Envelope>,
    opened: &[Opened],
) -> Result<Vec<Envelope>, &'static str> {
    for item in opened {
        let envelope = envelopes
            .get_mut(item.index)
            .ok_or("opened record names no envelope of the batch")?;
        let record = kyubi_core::Record::from_bytes(&item.record)
            .map_err(|_| "opened record does not decode")?;
        kyubi_observation_contract::validate(&record)
            .map_err(|_| "invalid observation evidence")?;
        *envelope = envelope.opened(record);
    }
    Ok(envelopes)
}

/// A batch as a package receives it: the stored bytes of each envelope, unchanged, and the
/// old-layout hints for the few sealed before open records.
pub fn to_delivery(envelopes: &[Envelope]) -> (Vec<Vec<u8>>, Vec<OldLayout>) {
    let mut old = Vec::new();
    let bytes = envelopes
        .iter()
        .enumerate()
        .map(|(index, envelope)| {
            let wire = envelope.to_wire();
            match wire[0] {
                2 => {}
                1 => old.push(OldLayout {
                    index,
                    record_len: Some(u32::from_be_bytes([wire[1], wire[2], wire[3], wire[4]])),
                }),
                _ => old.push(OldLayout {
                    index,
                    record_len: None,
                }),
            }
            envelope.to_bytes()
        })
        .collect();
    (bytes, old)
}

/// Decode a batch as a package receives it ([`to_delivery`]): one contiguous sealed chain.
///
/// # Errors
/// As [`decode_chain`], or a hint names no envelope of the batch.
pub fn decode_delivery(
    bytes: &[Vec<u8>],
    old: &[OldLayout],
) -> Result<Vec<Envelope>, &'static str> {
    if old.iter().any(|hint| hint.index >= bytes.len()) {
        return Err("old layout names no envelope of the batch");
    }
    let wire: Vec<Vec<u8>> = bytes
        .iter()
        .enumerate()
        .map(|(index, stored)| {
            let mut out = match old.iter().find(|hint| hint.index == index) {
                None => vec![2],
                Some(OldLayout {
                    record_len: Some(len),
                    ..
                }) => [&[1][..], &len.to_be_bytes()].concat(),
                Some(_) => vec![0],
            };
            out.extend_from_slice(stored);
            out
        })
        .collect();
    decode_chain(&wire)
}

/// Decode one delivery batch whose size the host adjusts: any number of records, bounded
/// only by the request bytes that carried them.
///
/// # Errors
/// The batch is empty, an envelope is invalid, or the records are not one contiguous chain.
pub fn decode_chain(bytes: &[Vec<u8>]) -> Result<Vec<Envelope>, &'static str> {
    if bytes.is_empty() {
        return Err("invalid delivery batch size");
    }
    let mut records: Vec<Envelope> = Vec::with_capacity(bytes.len());
    for bytes in bytes {
        let next = from_host_wire(bytes)?;
        if let Some(previous) = records.last()
            && (previous.id().next().ok() != Some(next.id()) || previous.hash() != next.prev_hash())
        {
            return Err("delivery batch is not a contiguous sealed chain");
        }
        records.push(next);
    }
    Ok(records)
}
/// Host-owned handling of records a destination never accepts. Settings, not code:
/// shipped defaults live in `config/set-aside.toml`, a site overrides them per destination.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAsidePolicy {
    /// Refusals in a row that stop the destination; 1 stops on the first refusal.
    pub refusals_in_row: std::num::NonZeroU32,
    /// Largest total size of set-aside records kept for one destination, in bytes.
    pub store_bytes: NonZeroU64,
}
/// One record a destination never accepted, kept beside its position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetAsideRecord {
    /// Sealed sequence of the refused record.
    pub seq: SeqId,
    /// Exact sealed envelope bytes.
    pub envelope: Vec<u8>,
    /// First cause the destination gave.
    pub cause: String,
}
/// What `status` shows for one destination's set-aside store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetAsideSummary {
    /// Records currently set aside.
    pub count: u64,
    /// Cause of the earliest record still set aside.
    pub first_cause: Option<String>,
    /// Why the destination stopped, while it waits for a person.
    pub stopped: Option<String>,
}
/// Why a record could not be set aside.
#[derive(Debug)]
pub enum SetAsideError {
    /// The store reached its size limit; the destination must stop.
    Full,
    /// Reading or writing the set-aside store failed (I/O or a damaged record); carries the cause.
    Storage(kyubi_core::AdapterError),
}
impl std::fmt::Display for SetAsideError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Full => f.write_str("set-aside store is full"),
            Self::Storage(error) => write!(f, "set-aside store failed: {error}"),
        }
    }
}
impl std::error::Error for SetAsideError {}
impl From<std::io::Error> for SetAsideError {
    fn from(error: std::io::Error) -> Self {
        Self::Storage(error.into())
    }
}
/// Durable store for never-accepted records, injected beside the position store.
pub trait SetAsideStore: Send + Sync {
    /// Keep one refused record. Keeping the same sequence again changes nothing and
    /// returns false, so a restart between this and the position never doubles it.
    ///
    /// # Errors
    /// The store cannot persist the record or its configured budget is exhausted.
    fn put(
        &self,
        destination: &str,
        log: &LogId,
        record: &SetAsideRecord,
        limit: NonZeroU64,
    ) -> Result<bool, SetAsideError>;
    /// Every record still set aside, in sequence order.
    ///
    /// # Errors
    /// The store cannot read the destination records.
    fn list(&self, destination: &str, log: &LogId) -> Result<Vec<SetAsideRecord>, SetAsideError>;
    /// Forget one record after the destination confirmed it.
    ///
    /// # Errors
    /// The store cannot remove the selected record.
    fn remove(&self, destination: &str, log: &LogId, seq: SeqId) -> Result<(), SetAsideError>;
    /// Count, first cause and stop state.
    ///
    /// # Errors
    /// The store cannot read its bounded summary.
    fn summary(&self, destination: &str, log: &LogId) -> Result<SetAsideSummary, SetAsideError>;
    /// Record the stop durably. Returns false when it was already stopped.
    ///
    /// # Errors
    /// The store cannot persist the stopped state.
    fn stop(&self, destination: &str, log: &LogId, reason: &str) -> Result<bool, SetAsideError>;
    /// A person resumes the destination.
    ///
    /// # Errors
    /// The store cannot persist the resumed state.
    fn resume(&self, destination: &str, log: &LogId) -> Result<(), SetAsideError>;
}
/// What `status` shows of one destination's counted losses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LossSummary {
    /// Values written as no value in records the destination confirmed.
    pub values: u64,
    /// The first loss counted ([`Lost::cause`]).
    pub first_cause: Option<String>,
    /// The newest position counted; a confirmation at or before it is not counted again.
    pub through: Option<SeqId>,
}
/// Durable count of the values a destination's confirmed records were written without,
/// injected beside the position store.
pub trait LossStore: Send + Sync {
    /// Count `lost`, the losses of the confirmed records through `through`, with `cause` its
    /// first as status shows it. Counting at or before the newest position already counted
    /// changes nothing and returns false, so a restart between this and the position never
    /// doubles it.
    ///
    /// # Errors
    /// The store cannot read or persist the count.
    fn count(
        &self,
        destination: &str,
        log: &LogId,
        through: SeqId,
        values: u64,
        cause: &str,
    ) -> Result<bool, kyubi_core::AdapterError>;
    /// The count, its first cause and the newest position counted.
    ///
    /// # Errors
    /// The store cannot read the count.
    fn losses(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<LossSummary, kyubi_core::AdapterError>;
}
/// What a destination's bookmark says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bookmark {
    /// No bookmark: a new destination, which starts where its settings say.
    New,
    /// Delivered through this sequence; `None` means "from the beginning", chosen by a person.
    At(Option<SeqId>),
}
/// Where a new destination starts. A setting, never a guess about a damaged bookmark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartPoint {
    /// The first sealed record.
    Beginning,
    /// After the sealed head when the destination first runs.
    Now,
}
/// Host-owned handling of a destination on a bad day. Settings, not code: shipped
/// defaults are `config/destination-host.toml`, replaced per site or destination.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostPolicy {
    /// Where a destination without a bookmark starts.
    pub start: StartPoint,
    /// Smallest batch: sizes are never cut below it.
    pub min_batch_records: NonZeroUsize,
    /// Smallest in-flight window: never cut below it.
    pub min_in_flight: NonZeroUsize,
    /// Steady confirmations in a row before the sizes grow one step; after a cut for rising
    /// latency, confirmations before latency can cut again.
    pub grow_after: std::num::NonZeroU32,
    /// Records one growth step adds to the batch.
    pub grow_batch_records: NonZeroUsize,
    /// Messages one growth step adds to the in-flight window.
    pub grow_in_flight: NonZeroUsize,
    /// Share of the sizes a cut keeps, in percent (1..=99): after a timeout, a refusal, an
    /// error or rising latency.
    pub keep_percent: u8,
    /// Time per record this many percent above the steady time per record is rising latency.
    pub latency_rise_percent: std::num::NonZeroU32,
    /// Weight of the newest confirmation in the steady latency and rate, in percent (1..=100).
    pub smoothing_percent: u8,
    /// Sizes stop growing once one batch takes this share of the confirmation deadline, in
    /// percent (1..=100).
    pub ack_target_percent: u8,
    /// Bytes of batches waiting for confirmation, all destinations of this host together.
    /// The top-level value is the host's; a destination section cannot change it.
    pub delivery_memory_bytes: NonZeroUsize,
    /// Timeouts of one record at the smallest batch before the destination stops.
    pub slow_tries: std::num::NonZeroU32,
    /// First wait after a failure, in milliseconds.
    pub wait_initial_ms: NonZeroU64,
    /// Longest wait, in milliseconds.
    pub wait_max_ms: NonZeroU64,
    /// Each wait is the previous one times this.
    pub wait_multiplier: std::num::NonZeroU32,
    /// Random share added to each wait, in percent (0..=100), so destinations spread out.
    pub wait_spread_percent: u8,
    /// Failures in a row after which the destination counts as down (one outage record).
    pub down_after: std::num::NonZeroU32,
    /// Ceiling of records per second delivered to one destination.
    pub records_per_second: NonZeroU64,
    /// Restarts of a destination that ended, per rolling hour, before it stops and alarms.
    pub restarts_per_hour: std::num::NonZeroU32,
    /// Bytes of a package's error output kept to show with its cause.
    pub kept_output_bytes: NonZeroUsize,
}
impl HostPolicy {
    /// Refuse settings that cannot work, naming the setting.
    ///
    /// # Errors
    /// A setting that cannot work with this package, named in the message.
    pub fn validate(&self, ceiling: &DeliveryPolicy) -> Result<(), String> {
        if self.min_batch_records > ceiling.batch_records {
            return Err("min_batch_records exceeds the host's batch ceiling".into());
        }
        if self.min_in_flight > ceiling.in_flight {
            return Err("min_in_flight exceeds the host's in-flight ceiling".into());
        }
        if !(1..=99).contains(&self.keep_percent) {
            return Err("keep_percent must be 1..=99".into());
        }
        if !(1..=100).contains(&self.smoothing_percent) {
            return Err("smoothing_percent must be 1..=100".into());
        }
        if !(1..=100).contains(&self.ack_target_percent) {
            return Err("ack_target_percent must be 1..=100".into());
        }
        if self.delivery_memory_bytes < ceiling.request_bytes {
            return Err("delivery_memory_bytes is smaller than one request".into());
        }
        if self.wait_initial_ms > self.wait_max_ms {
            return Err("wait_initial_ms exceeds wait_max_ms".into());
        }
        if self.wait_spread_percent > 100 {
            return Err("wait_spread_percent exceeds 100".into());
        }
        Ok(())
    }
}
/// A record in force kept with a checkpoint: its position, and its [`in_force_wire`] bytes.
pub type KeptRecord = (SeqId, Vec<u8>);

/// The record in force a destination confirmed, kept with its checkpoint
/// ([`PositionStore::keep_in_force`]) so a destination that resumes mid-log is handed it without
/// reading the log: kept again, before the checkpoint moves past it, each time a newer one is
/// confirmed. A person who moves the checkpoint drops it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptInForce {
    /// The newest record in force confirmed; none: none confirmed.
    pub record: Option<KeptRecord>,
    /// The one it replaced and the checkpoint it stayed in force through: what a destination
    /// resumes with when the checkpoint was not saved after this was kept.
    pub prior: Option<(Option<KeptRecord>, SeqId)>,
}
impl KeptInForce {
    /// The record in force before `from`; `None` when this does not say (the log is read).
    #[must_use]
    pub fn before(&self, from: SeqId) -> Option<Option<&KeptRecord>> {
        let Some(before) = from.get().checked_sub(1).filter(|before| *before > 0) else {
            return Some(None);
        };
        match &self.record {
            None => Some(None),
            Some(record) if record.0.get() <= before => Some(Some(record)),
            Some(_) => match &self.prior {
                Some((prior, through))
                    if before <= through.get()
                        && prior.as_ref().is_none_or(|p| p.0.get() <= before) =>
                {
                    Some(prior.as_ref())
                }
                _ => None,
            },
        }
    }
}

/// Independent durable progress, injected by composition and advanced after confirmation only.
pub trait PositionStore: Send + Sync {
    /// The record in force kept with this destination's checkpoint; `None` when none is kept.
    /// Every store says, so a destination never falls back to reading the whole log unasked.
    ///
    /// # Errors
    /// The kept record cannot be read.
    fn kept_in_force(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<Option<KeptInForce>, kyubi_core::AdapterError>;
    /// Keep `kept` with the checkpoint, durably, before a checkpoint past its record is saved.
    ///
    /// # Errors
    /// It cannot be kept.
    fn keep_in_force(
        &self,
        destination: &str,
        log: &LogId,
        kept: &KeptInForce,
    ) -> Result<(), kyubi_core::AdapterError>;
    /// Select a reviewed delivery layout revision. Changed revisions replay the same sealed path.
    ///
    /// # Errors
    /// The store cannot validate or migrate the captured destination binding.
    fn select_revision(
        &self,
        _destination: &str,
        _log: &LogId,
        _revision: &str,
    ) -> Result<(), kyubi_core::AdapterError> {
        Ok(())
    }

    /// The confirmed position. Missing is `None`; a bookmark that exists but cannot be
    /// read, is damaged or belongs to another log is an error, never "start again".
    ///
    /// # Errors
    /// The bookmark cannot be read, is damaged or belongs to another log.
    fn load(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<Option<SeqId>, kyubi_core::AdapterError>;
    /// Whether a bookmark exists, and what it says.
    ///
    /// # Errors
    /// As for [`Self::load`].
    fn bookmark(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<Bookmark, kyubi_core::AdapterError> {
        Ok(match self.load(destination, log)? {
            None => Bookmark::New,
            at => Bookmark::At(at),
        })
    }
    /// Persist a confirmed contiguous prefix atomically.
    ///
    /// # Errors
    /// The store cannot persist the confirmed delivery position.
    fn save(
        &self,
        destination: &str,
        log: &LogId,
        through: SeqId,
    ) -> Result<(), kyubi_core::AdapterError>;
}
