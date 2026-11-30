//! Kokonoe's JSON payloads (ADR 0018, M6 step 3): one UTF-8 JSON object per
//! sealed record, ready for a topic of the kokonoe topic tree. Broker-agnostic,
//! no I/O, no JSON dependency (the writer is hand-written; its output is
//! checked against `serde_json` in the tests).
//!
//! Three record kinds are published; every other record (checks, tombstones,
//! mapping changes) is not a point message and gives `None`:
//!
//! | Record | Message | Goes to |
//! |---|---|---|
//! | `RawPayload` | value | `state` |
//! | `DataGap` | gap (`value:null`, `quality:"bad"`: a gap is never a value) | `state` |
//! | `GapRecovery` | recovery link | `_recovery` |
//!
//! Every key is always present, in a fixed order; an absent part is `null`
//! (ADR 0018: "`gap` null or ..."), except `valueEncoding`, which appears only
//! when the value is not plain JSON (see [`encode`]). `seq` is the global
//! seal id of the record (not the Sparkplug `seq`); `recordRef` is
//! `<edge>/raw#<seq>`.
//!
//! [`Latest`] and [`replaces_latest`] are the forward-only rule for the
//! retained view (ADR 0018, Gaps): a gap always replaces the latest; a
//! backfilled value replaces it only if its source time is at or after it.

use std::collections::BTreeMap;

use kyubi_presentation::QualityWords;

// The deepest nesting accepted in a `Json`-encoded value, from the MQTT package's payload budget.
include!(concat!(env!("OUT_DIR"), "/payload_depth.rs"));

/// The deepest nesting accepted in a `Json`-encoded value.
const MAX_JSON_DEPTH: usize = PAYLOAD_JSON_DEPTH;

pub mod topics;
pub mod wire;
use kyubi_core::Envelope;
use kyubi_core::GapCause;
use kyubi_core::PayloadEncoding;
use kyubi_core::Record;
use kyubi_core::TimestampMs;
use kyubi_core::{LateDelivery, QualityClass, RawReading};
use kyubi_core::{LogId, RecordRef};
use kyubi_history_contract::{GapRecovery, NotRecoverableReason, PartialReason, RecoveryOutcome};
pub use topics::{Topics, join};

/// The payload schema version, the `schemaVersion` key.
pub const SCHEMA_VERSION: u32 = 1;

/// The number of the mapping bundle (NNNN, ADR 0009) that named a topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MappingVersion(u32);

impl MappingVersion {
    /// Wraps a bundle number.
    pub const fn new(number: u32) -> Self {
        Self(number)
    }

    /// The bundle number.
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// What a payload says about a record that the record itself does not hold.
#[derive(Debug, Clone, Copy)]
pub struct Identity<'a> {
    /// Whether the point comes from the mapping (`mapped`).
    pub mapped: bool,
    /// The bundle that named the topic; `None` before any bundle exists.
    pub mapping_version: Option<MappingVersion>,
    /// The ontology kind of the equipment (ADR 0017), if known.
    pub kind: Option<&'a str>,
}

/// How a message is spelled: the publication layout's keys and quality words, the optional point
/// identity key.
#[derive(Debug, Clone, Copy)]
pub struct Spelling<'a> {
    /// Logical field slot to emitted JSON key; every role is present (validated by the owner).
    pub keys: &'a BTreeMap<String, String>,
    /// The quality words.
    pub quality: &'a QualityWords,
    /// The point identity key, when the installed context capability adds one.
    pub point_identity: Option<&'a str>,
}

impl Spelling<'_> {
    /// The emitted key of a role.
    pub fn key(&self, role: &str) -> &str {
        #[allow(clippy::expect_used, reason = "validated complete role table")]
        self.keys
            .get(role)
            .map(String::as_str)
            .expect("declared output role")
    }
}

/// Which topic a message belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    /// A value or a gap: the point's `state` topic.
    State,
    /// A gap's recovery link: the signal's `_recovery` topic (meta tree).
    Recovery,
}

/// One encoded message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KokonoeMessage {
    kind: MessageKind,
    json: String,
}

impl KokonoeMessage {
    /// A message of `kind` with this JSON text.
    pub fn new(kind: MessageKind, json: String) -> Self {
        Self { kind, json }
    }

    /// Which topic it goes to.
    pub fn kind(&self) -> MessageKind {
        self.kind
    }

    /// The JSON text.
    pub fn as_str(&self) -> &str {
        &self.json
    }

    /// The JSON as UTF-8 bytes.
    pub fn as_bytes(&self) -> &[u8] {
        self.json.as_bytes()
    }

    /// The JSON text, owned.
    pub fn into_json(self) -> String {
        self.json
    }

    /// The JSON as owned UTF-8 bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.json.into_bytes()
    }
}

/// Encodes the sealed `envelope` of `log` as a message. `None` for a record
/// that is not published.
///
/// `value` is decoded per the channel's [`PayloadEncoding`]:
/// numbers and booleans as JSON numbers and booleans, `Utf8` as a string,
/// `Json` as the document itself, `Bytes` as lowercase hex
/// (`valueEncoding:"hex"`). A value that cannot be decoded (wrong length,
/// invalid UTF-8 or JSON, NaN or infinity) is `null` with `quality:"bad"`.
/// A reading
/// whose source gave no quality is `"uncertain"` with `status:null`: `"good"`
/// only for an explicit Good. A gap's `sourceTime` is its start (`gap.from`);
/// the detection time is `gap.detectedAt`.
pub fn encode(
    log: &LogId,
    envelope: &Envelope,
    ctx: &Identity<'_>,
    layout: &Spelling<'_>,
) -> Option<KokonoeMessage> {
    let view = kyubi_observation_contract::reading_view(envelope).ok()?;
    let envelope = &*view;
    let record_ref = RecordRef {
        log: log.clone(),
        seq: envelope.id(),
    };
    let (kind, mut json) = match envelope.record() {
        Record::RawPayload(reading) => (
            MessageKind::State,
            value_json(reading, &record_ref, ctx, layout),
        ),
        Record::DataGap(gap) => (
            MessageKind::State,
            gap_json(
                gap.cause,
                gap.last_seen,
                gap.detected_at,
                &record_ref,
                ctx,
                layout,
            ),
        ),
        _ => match envelope.open::<kyubi_history_contract::GapRecovery>() {
            Some(Ok(recovery)) => (
                MessageKind::Recovery,
                recovery_json(&recovery, &record_ref, ctx, layout),
            ),
            _ => return None,
        },
    };
    // A record whose site is unknown is not published under a guessed site.
    let site = envelope.site(log).ok()?;
    json.pop();
    json.push_str(&format!(
        ",{}:{}}}",
        quote(layout.key("site")),
        quote(site.as_str())
    ));
    Some(KokonoeMessage { kind, json })
}

/// What the retained view holds for a point, as far as the forward-only rule
/// needs to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Latest {
    /// A value, with where it came from and its source time (the receive time
    /// if the source gave none).
    Value {
        /// Live, or recovered from history.
        origin: Origin,
        /// The payload's `sourceTime`.
        time: TimestampMs,
    },
    /// A gap, at the time it was detected.
    Gap {
        /// When the gap was detected.
        time: TimestampMs,
    },
}

/// Where a value came from: the payload's `source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Read as it happened.
    Live,
    /// Recovered from the source's history (ADR 0015).
    Backfill,
    /// Pushed in late by an operator from a sidecar's dead-letter table (ADR
    /// 0005). The record does not say how it was first read, so no other
    /// origin is claimed.
    Operator,
}

impl Origin {
    /// Where a reading came from: backfilled, pushed in by an operator, or live.
    pub fn of(reading: &RawReading) -> Self {
        match reading.late {
            Some(LateDelivery::Backfill { .. }) => Self::Backfill,
            Some(LateDelivery::Operator { .. }) => Self::Operator,
            None => Self::Live,
        }
    }

    /// The payload's `source` word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Backfill => "backfill",
            Self::Operator => "operator",
        }
    }
}

impl Latest {
    /// The entry a record would make; `None` for a record that is not a value or a gap.
    pub fn of(record: &Record) -> Option<Self> {
        match record {
            Record::RawPayload(r) => Some(Self::Value {
                origin: Origin::of(r),
                time: r.t_origin.unwrap_or(r.t_wall),
            }),
            Record::DataGap(g) => Some(Self::Gap {
                time: g.detected_at,
            }),
            _ => kyubi_observation_contract::latest(record)
                .ok()
                .flatten()
                .map(|r| Self::Value {
                    origin: Origin::of(&r),
                    time: r.t_origin.unwrap_or(r.t_wall),
                }),
        }
    }

    /// The entry's time.
    pub fn time(&self) -> TimestampMs {
        match self {
            Self::Value { time, .. } | Self::Gap { time } => *time,
        }
    }
}

/// Whether `candidate` becomes the retained latest in place of `current`.
///
/// Nothing yet: it does. A gap: it does, so a new subscriber sees "no current
/// data", not a stale value. A live value: it does. A late value (backfilled,
/// or pushed in by an operator): only if its source time is at or after the
/// current latest's time, so a late old value never rewinds the view (not even
/// over the gap it was recovered for). A gap counts at its detection time.
pub fn replaces_latest(current: Option<&Latest>, candidate: &Latest) -> bool {
    let Some(current) = current else {
        return true;
    };
    match candidate {
        Latest::Gap { .. }
        | Latest::Value {
            origin: Origin::Live,
            ..
        } => true,
        Latest::Value {
            origin: Origin::Backfill | Origin::Operator,
            time,
        } => *time >= current.time(),
    }
}

/// The retained `kokonoe-meta/<edge>/_status` message (ADR 0018, Birth):
/// `{"schemaVersion":1,"status":"online"}` at birth, `"offline"` as the will.
pub fn status_json(online: bool, layout: &Spelling<'_>) -> String {
    let key_schema_version = quote(layout.key("schema_version"));
    let key_status = quote(layout.key("status"));

    let status = if online { "online" } else { "offline" };
    format!("{{{key_schema_version}:{SCHEMA_VERSION},{key_status}:\"{status}\"}}")
}

fn value_json(
    reading: &RawReading,
    record_ref: &RecordRef,
    ctx: &Identity<'_>,
    layout: &Spelling<'_>,
) -> String {
    let key_gap = quote(layout.key("gap"));
    let key_gap_record = quote(layout.key("gap_record"));
    let key_quality = quote(layout.key("quality"));
    let key_recovery = quote(layout.key("recovery"));
    let key_schema_version = quote(layout.key("schema_version"));
    let key_source = quote(layout.key("source"));
    let key_source_time = quote(layout.key("source_time"));
    let key_source_time_present = quote(layout.key("source_time_present"));
    let key_status = quote(layout.key("status"));
    let key_value = quote(layout.key("value"));
    let key_value_encoding = quote(layout.key("value_encoding"));

    let decoded = decode(reading.channel.encoding, reading.payload.as_bytes());
    let source_class = reading
        .source_quality
        .map_or(QualityClass::Uncertain, |q| q.class);
    let quality = worst(source_class, decoded.floor);
    let status = reading
        .source_quality
        .and_then(|q| q.native)
        .map_or_else(|| "null".to_owned(), |n| n.to_string());
    let (time, present) = match reading.t_origin {
        Some(t) => (t, true),
        None => (reading.t_wall, false),
    };
    let encoding = decoded.marker.map_or_else(String::new, |m| {
        format!(",{key_value_encoding}:{}", quote(m))
    });
    let recovery = match &reading.late {
        Some(LateDelivery::Backfill { gap }) => {
            format!("{{{key_gap_record}:{}}}", quote(&gap.to_string()))
        }
        _ => "null".to_owned(),
    };
    let point = layout
        .point_identity
        .map(|key| {
            format!(
                ",{}:{}",
                quote(key),
                quote(&reading.channel.id().to_string())
            )
        })
        .unwrap_or_default();
    format!(
        "{{{key_schema_version}:{SCHEMA_VERSION},{key_value}:{value}{encoding},{key_quality}:{quality},\
         {key_status}:{status},{key_source_time}:{time},{key_source_time_present}:{present},\
         {identity},{key_source}:{source},{key_gap}:null,{key_recovery}:{recovery}{point}}}",
        value = decoded.json,
        quality = quote(layout.quality.word(quality)),
        time = iso8601(time).map_or_else(|| "null".to_owned(), |t| quote(&t)),
        identity = identity(record_ref, ctx, layout),
        source = quote(Origin::of(reading).as_str()),
    )
}

fn gap_json(
    cause: GapCause,
    from: TimestampMs,
    to: TimestampMs,
    record_ref: &RecordRef,
    ctx: &Identity<'_>,
    layout: &Spelling<'_>,
) -> String {
    let key_cause = quote(layout.key("cause"));
    let key_detected_at = quote(layout.key("detected_at"));
    let key_from = quote(layout.key("from"));
    let key_gap = quote(layout.key("gap"));
    let key_quality = quote(layout.key("quality"));
    let key_record_ref = quote(layout.key("record_ref"));
    let key_recovery = quote(layout.key("recovery"));
    let key_schema_version = quote(layout.key("schema_version"));
    let key_source = quote(layout.key("source"));
    let key_source_time = quote(layout.key("source_time"));
    let key_source_time_present = quote(layout.key("source_time_present"));
    let key_status = quote(layout.key("status"));
    let key_to = quote(layout.key("to"));
    let key_value = quote(layout.key("value"));

    let time = |t| iso8601(t).map_or_else(|| "null".to_owned(), |s| quote(&s));
    format!(
        "{{{key_schema_version}:{SCHEMA_VERSION},{key_value}:null,{key_quality}:{bad_quality},{key_status}:null,\
         {key_source_time}:{from_time},{key_source_time_present}:false,{identity},{key_source}:\"live\",\
         {key_gap}:{{{key_cause}:{cause},{key_from}:{from_time},{key_to}:{to_time},{key_detected_at}:{to_time},{key_record_ref}:{reference}}},\
         {key_recovery}:null}}",
        bad_quality = quote(&layout.quality.bad),
        to_time = time(to),
        from_time = time(from),
        identity = identity(record_ref, ctx, layout),
        cause = quote(cause_name(cause)),
        reference = quote(&record_ref.to_string()),
    )
}

fn recovery_json(
    recovery: &GapRecovery,
    record_ref: &RecordRef,
    ctx: &Identity<'_>,
    layout: &Spelling<'_>,
) -> String {
    let key_conflicts = quote(layout.key("conflicts"));
    let key_gap_record = quote(layout.key("gap_record"));
    let key_kind = quote(layout.key("kind"));
    let key_outcome = quote(layout.key("outcome"));
    let key_reason = quote(layout.key("reason"));
    let key_recovered = quote(layout.key("recovered"));
    let key_recovery = quote(layout.key("recovery"));
    let key_schema_version = quote(layout.key("schema_version"));

    let (kind, reason) = match recovery.outcome {
        RecoveryOutcome::Full => ("full", None),
        RecoveryOutcome::Partial(r) => ("partial", Some(partial_name(r))),
        RecoveryOutcome::NotRecoverable(r) => ("notRecoverable", Some(not_recoverable_name(r))),
    };
    let recovered = recovery.recovered.as_ref().map_or(0, |r| r.count.get());
    let conflicts = recovery.dedupe.as_ref().map_or(0, |d| d.conflict_count());
    format!(
        "{{{key_schema_version}:{SCHEMA_VERSION},{identity},{key_recovery}:{{{key_outcome}:{{\
         {key_kind}:{kind},{key_reason}:{reason}}},{key_recovered}:{recovered},{key_conflicts}:{conflicts},\
         {key_gap_record}:{gap}}}}}",
        identity = identity(record_ref, ctx, layout),
        kind = quote(kind),
        reason = reason.map_or_else(|| "null".to_owned(), quote),
        gap = quote(&recovery.gap.to_string()),
    )
}

/// `seq`, `recordRef`, `mappingVersion`, `kind`, `mapped`: the keys every message shares.
fn identity(record_ref: &RecordRef, ctx: &Identity<'_>, layout: &Spelling<'_>) -> String {
    let key_kind = quote(layout.key("kind"));
    let key_mapped = quote(layout.key("mapped"));
    let key_mapping_version = quote(layout.key("mapping_version"));
    let key_record_ref = quote(layout.key("record_ref"));
    let key_seq = quote(layout.key("seq"));

    format!(
        "{key_seq}:{seq},{key_record_ref}:{reference},{key_mapping_version}:{version},{key_kind}:{kind},\
         {key_mapped}:{mapped}",
        seq = record_ref.seq.get(),
        reference = quote(&record_ref.to_string()),
        version = ctx
            .mapping_version
            .map_or_else(|| "null".to_owned(), |v| v.get().to_string()),
        kind = ctx.kind.map_or_else(|| "null".to_owned(), quote),
        mapped = ctx.mapped,
    )
}

/// A gap cause's published name: the table in `config/kinds.toml`.
pub fn cause_name(cause: GapCause) -> &'static str {
    kyubi_presentation::gap_cause_name(cause)
}

const fn partial_name(reason: PartialReason) -> &'static str {
    match reason {
        PartialReason::CutShort => "cutShort",
        PartialReason::BadResult => "badResult",
        PartialReason::Failed => "failed",
    }
}

const fn not_recoverable_name(reason: NotRecoverableReason) -> &'static str {
    match reason {
        NotRecoverableReason::NoHistory => "noHistory",
        NotRecoverableReason::TooOld => "tooOld",
        NotRecoverableReason::Unencodable => "unencodable",
    }
}

const fn quality_rank(class: QualityClass) -> u8 {
    match class {
        QualityClass::Good => 0,
        QualityClass::Uncertain => 1,
        QualityClass::Bad => 2,
    }
}

/// The worse of two qualities.
pub fn worst(a: QualityClass, b: QualityClass) -> QualityClass {
    if quality_rank(b) > quality_rank(a) {
        b
    } else {
        a
    }
}

/// A decoded value: its JSON text, a `valueEncoding` marker if the value is not
/// plain JSON, and the best quality it can have.
struct Decoded {
    json: String,
    marker: Option<&'static str>,
    floor: QualityClass,
}

impl Decoded {
    fn ok(json: String) -> Self {
        Self {
            json,
            marker: None,
            floor: QualityClass::Good,
        }
    }

    fn bad() -> Self {
        Self {
            json: "null".to_owned(),
            marker: None,
            floor: QualityClass::Bad,
        }
    }
}

fn decode(encoding: PayloadEncoding, bytes: &[u8]) -> Decoded {
    use kyubi_core::ScalarValue;
    if let Some(value) = encoding.decode_scalar(bytes) {
        return match value {
            ScalarValue::Float32(value) => {
                float(f64::from(value), || float_text(value, f64::from(value)))
            }
            ScalarValue::Float64(value) => float(value, || float_text(value, value)),
            ScalarValue::Signed(value) => Decoded::ok(value.to_string()),
            ScalarValue::Unsigned(value) => Decoded::ok(value.to_string()),
            ScalarValue::Boolean(value) => Decoded::ok(value.to_string()),
        };
    }
    use PayloadEncoding as E;
    match encoding {
        E::Utf8 => {
            std::str::from_utf8(bytes).map_or_else(|_| Decoded::bad(), |s| Decoded::ok(quote(s)))
        }
        E::Json => match std::str::from_utf8(bytes) {
            Ok(text) if is_valid_json(text) => Decoded::ok(text.trim().to_owned()),
            _ => Decoded::bad(),
        },
        E::Bytes => {
            let hex = format!("\"{}\"", kyubi_fs::hex::encode(bytes));
            Decoded {
                json: hex,
                marker: Some("hex"),
                floor: QualityClass::Good,
            }
        }
        _ => Decoded::bad(),
    }
}

fn float(value: f64, text: impl FnOnce() -> String) -> Decoded {
    if value.is_finite() {
        Decoded::ok(text())
    } else {
        Decoded::bad()
    }
}

/// A finite float as a JSON number shortest-round-trip: plain digits, or exponent form
/// at or above 1e21 and below 1e-7 (as JavaScript prints), so no value runs to hundreds of
/// digits.
fn float_text<T: std::fmt::Display + std::fmt::LowerExp>(value: T, as_f64: f64) -> String {
    let magnitude = as_f64.abs();
    if magnitude >= 1e21 || (magnitude != 0.0 && magnitude < 1e-7) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

/// `text` as a JSON string.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `t` as ISO 8601 UTC with milliseconds, `2023-11-14T22:13:20.123Z`. `None`
/// outside the years 0000 to 9999.
fn iso8601(t: TimestampMs) -> Option<String> {
    let (year, month, day, hour, minute, second, milli) = kyubi_fs::calendar::parts_ms(t.get());
    if !(0..=9999).contains(&year) {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z"
    ))
}

/// Whether `text` is exactly one JSON value (RFC 8259), at most
/// [`MAX_JSON_DEPTH`] deep, with every `\u` escape part of a valid surrogate pair.
pub fn is_valid_json(text: &str) -> bool {
    let mut p = JsonScan {
        b: text.as_bytes(),
        i: 0,
    };
    p.space();
    p.value(0) && {
        p.space();
        p.i == p.b.len()
    }
}

struct JsonScan<'a> {
    b: &'a [u8],
    i: usize,
}

impl JsonScan<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let hit = self.peek() == Some(byte);
        if hit {
            self.i += 1;
        }
        hit
    }

    fn word(&mut self, word: &[u8]) -> bool {
        let hit = self.b[self.i..].starts_with(word);
        if hit {
            self.i += word.len();
        }
        hit
    }

    fn value(&mut self, depth: usize) -> bool {
        if depth > MAX_JSON_DEPTH {
            return false;
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string(),
            Some(b't') => self.word(b"true"),
            Some(b'f') => self.word(b"false"),
            Some(b'n') => self.word(b"null"),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => false,
        }
    }

    fn object(&mut self, depth: usize) -> bool {
        self.i += 1;
        self.space();
        if self.eat(b'}') {
            return true;
        }
        loop {
            self.space();
            if !(self.peek() == Some(b'"') && self.string()) {
                return false;
            }
            self.space();
            if !self.eat(b':') {
                return false;
            }
            self.space();
            if !self.value(depth + 1) {
                return false;
            }
            self.space();
            if self.eat(b'}') {
                return true;
            }
            if !self.eat(b',') {
                return false;
            }
        }
    }

    fn array(&mut self, depth: usize) -> bool {
        self.i += 1;
        self.space();
        if self.eat(b']') {
            return true;
        }
        loop {
            self.space();
            if !self.value(depth + 1) {
                return false;
            }
            self.space();
            if self.eat(b']') {
                return true;
            }
            if !self.eat(b',') {
                return false;
            }
        }
    }

    fn digits(&mut self) -> bool {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i > start
    }

    fn number(&mut self) -> bool {
        let start = self.i;
        self.eat(b'-');
        if self.eat(b'0') {
            // A leading zero stands alone.
        } else if !(matches!(self.peek(), Some(b'1'..=b'9')) && self.digits()) {
            return false;
        }
        if self.eat(b'.') && !self.digits() {
            return false;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            if !self.digits() {
                return false;
            }
        }
        // A number past a finite double is no value a reader can hold: refused, as serde_json
        // refuses it.
        std::str::from_utf8(&self.b[start..self.i])
            .ok()
            .and_then(|text| text.parse::<f64>().ok())
            .is_some_and(f64::is_finite)
    }

    /// Four hex digits, as a number.
    fn hex4(&mut self) -> Option<u32> {
        let digits = self.b.get(self.i..self.i + 4)?;
        let mut n = 0;
        for d in digits {
            n = n * 16 + char::from(*d).to_digit(16)?;
        }
        self.i += 4;
        Some(n)
    }

    fn string(&mut self) -> bool {
        self.i += 1;
        loop {
            match self.peek() {
                None | Some(0..=0x1f) => return false,
                Some(b'"') => {
                    self.i += 1;
                    return true;
                }
                Some(b'\\') => {
                    self.i += 1;
                    let Some(escape) = self.peek() else {
                        return false;
                    };
                    self.i += 1;
                    match escape {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                        b'u' => {
                            let Some(first) = self.hex4() else {
                                return false;
                            };
                            match first {
                                0xD800..=0xDBFF => {
                                    let pair = self.eat(b'\\')
                                        && self.eat(b'u')
                                        && matches!(self.hex4(), Some(0xDC00..=0xDFFF));
                                    if !pair {
                                        return false;
                                    }
                                }
                                0xDC00..=0xDFFF => return false,
                                _ => {}
                            }
                        }
                        _ => return false,
                    }
                }
                Some(_) => self.i += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn json_ok(text: &str) -> bool {
        serde_json::from_str::<Value>(text).is_ok()
    }

    #[test]
    fn iso8601_has_milliseconds_and_utc() {
        for (ms, want) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (1_700_000_000_123, "2023-11-14T22:13:20.123Z"),
            (1_709_164_800_000, "2024-02-29T00:00:00.000Z"),
            (-1, "1969-12-31T23:59:59.999Z"),
            (253_402_300_799_999, "9999-12-31T23:59:59.999Z"),
            (-62_167_219_200_000, "0000-01-01T00:00:00.000Z"),
        ] {
            assert_eq!(iso8601(TimestampMs::new(ms)).as_deref(), Some(want), "{ms}");
        }
    }

    #[test]
    fn iso8601_is_none_outside_years_0_to_9999() {
        for ms in [253_402_300_800_000, -62_167_219_200_001, i64::MAX, i64::MIN] {
            assert_eq!(iso8601(TimestampMs::new(ms)), None, "{ms}");
        }
    }

    #[test]
    fn quote_escapes_what_json_requires() {
        let text = "a\"b\\c\nd\re\tf\u{1}g\u{1f}h ä €";
        assert_eq!(quote(text), r#""a\"b\\c\nd\re\tf\u0001g\u001fh ä €""#);
        assert_eq!(serde_json::from_str::<String>(&quote(text)).unwrap(), text);
    }

    #[test]
    fn json_scan_agrees_with_serde_json_on_a_corpus() {
        let deep_ok = format!("{}{}", "[".repeat(100), "]".repeat(100));
        let deep_bad = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let corpus = [
            "null",
            "true",
            "false",
            "0",
            "-0",
            "1",
            "-1.5e+3",
            "1E-2",
            "\"x\"",
            "[]",
            "{}",
            " [1, 2 ,{\"a\":[null]}] ",
            "{\"a\":1,\"b\":{\"c\":\"\\u00e9\\n\"}}",
            "\"\\ud83d\\ude00\"",
            "\"\\/\"",
            "\u{feff}1",
            "",
            " ",
            "01",
            "1.",
            ".5",
            "-",
            "+1",
            "1e",
            "1e+",
            "nul",
            "tru",
            "NaN",
            "Infinity",
            // A number past a finite double is no value a reader can hold (proptest seed 1E310).
            "1E310",
            "-1e309",
            "[1e400]",
            "1e308",
            "1e-400",
            "[1,]",
            "[,1]",
            "{\"a\"}",
            "{\"a\":}",
            "{a:1}",
            "{'a':1}",
            "[1 2]",
            "\"a",
            "\"\\x\"",
            "\"\\u12\"",
            "\"\\ud800\"",
            "\"\\udc00\"",
            "\"\\ud800\\u0041\"",
            "\"tab\there\"",
            "1 2",
            "[]]",
            "{}}",
            deep_ok.as_str(),
            deep_bad.as_str(),
        ];
        for text in corpus {
            assert_eq!(is_valid_json(text), json_ok(text), "{text:?}");
        }
    }

    proptest::proptest! {
        #[test]
        fn json_scan_agrees_with_serde_json_on_jsonish_text(text in "[\\[\\]{}\":,0-9eE+.\\-a-z\\\\ ]{0,24}") {
            proptest::prop_assert_eq!(is_valid_json(&text), json_ok(&text));
        }

        #[test]
        fn json_scan_agrees_with_serde_json_on_any_text(text in "\\PC{0,24}") {
            proptest::prop_assert_eq!(is_valid_json(&text), json_ok(&text));
        }
    }

    fn decoded(
        encoding: PayloadEncoding,
        bytes: &[u8],
    ) -> (String, QualityClass, Option<&'static str>) {
        let d = decode(encoding, bytes);
        (d.json, d.floor, d.marker)
    }

    #[test]
    fn plain_encodings_decode_to_json_values() {
        use PayloadEncoding as E;
        let good = QualityClass::Good;
        for (enc, bytes, want) in [
            (E::F32Be, 21.5f32.to_be_bytes().to_vec(), "21.5"),
            (E::F32Be, 3.0f32.to_be_bytes().to_vec(), "3"),
            (E::F32Be, 0.1f32.to_be_bytes().to_vec(), "0.1"),
            (E::F64Be, 0.1f64.to_be_bytes().to_vec(), "0.1"),
            (E::F64Be, (-0.0f64).to_be_bytes().to_vec(), "-0"),
            (E::I8, vec![0xff], "-1"),
            (E::U8, vec![0xff], "255"),
            (E::I16Be, (-2i16).to_be_bytes().to_vec(), "-2"),
            (E::U16Be, 65_535u16.to_be_bytes().to_vec(), "65535"),
            (E::I32Be, i32::MIN.to_be_bytes().to_vec(), "-2147483648"),
            (E::U32Be, u32::MAX.to_be_bytes().to_vec(), "4294967295"),
            (
                E::I64Be,
                i64::MIN.to_be_bytes().to_vec(),
                "-9223372036854775808",
            ),
            (
                E::U64Be,
                u64::MAX.to_be_bytes().to_vec(),
                "18446744073709551615",
            ),
            (E::Bool, vec![0], "false"),
            (E::Bool, vec![1], "true"),
            (E::Utf8, "a\"é".as_bytes().to_vec(), "\"a\\\"é\""),
            (E::Utf8, vec![], "\"\""),
            (E::Json, b" {\"a\": [1, 2]}\n".to_vec(), "{\"a\": [1, 2]}"),
        ] {
            assert_eq!(
                decoded(enc, &bytes),
                (want.to_owned(), good, None),
                "{enc:?} {bytes:?}"
            );
        }
    }

    #[test]
    fn bytes_are_lowercase_hex_with_a_marker() {
        assert_eq!(
            decoded(PayloadEncoding::Bytes, &[0x00, 0xAB, 0xff]),
            ("\"00abff\"".to_owned(), QualityClass::Good, Some("hex"))
        );
        assert_eq!(
            decoded(PayloadEncoding::Bytes, &[]),
            ("\"\"".to_owned(), QualityClass::Good, Some("hex"))
        );
    }

    #[test]
    fn what_cannot_be_decoded_is_null_and_bad() {
        use PayloadEncoding as E;
        let nan = f32::NAN.to_be_bytes().to_vec();
        let inf = f64::INFINITY.to_be_bytes().to_vec();
        let neg_inf = f64::NEG_INFINITY.to_be_bytes().to_vec();
        for (enc, bytes) in [
            (E::F32Be, nan),
            (E::F32Be, vec![1, 2, 3]),
            (E::F64Be, inf),
            (E::F64Be, neg_inf),
            (E::I16Be, vec![1]),
            (E::U32Be, vec![]),
            (E::I64Be, vec![0; 9]),
            (E::Bool, vec![2]),
            (E::Bool, vec![]),
            (E::Utf8, vec![0xff, 0xfe]),
            (E::Json, b"{\"a\":".to_vec()),
            (E::Json, vec![0xff]),
            (E::Json, b"NaN".to_vec()),
            (E::Json, b"1 2".to_vec()),
        ] {
            assert_eq!(
                decoded(enc, &bytes),
                ("null".to_owned(), QualityClass::Bad, None),
                "{enc:?} {bytes:?}"
            );
        }
    }

    #[test]
    fn worse_quality_wins() {
        use QualityClass::{Bad, Good, Uncertain};
        for (a, b, want) in [
            (Good, Good, Good),
            (Good, Uncertain, Uncertain),
            (Uncertain, Good, Uncertain),
            (Bad, Uncertain, Bad),
            (Uncertain, Bad, Bad),
            (Good, Bad, Bad),
        ] {
            assert_eq!(worst(a, b), want);
        }
    }

    fn value(origin: Origin, ms: i64) -> Latest {
        Latest::Value {
            origin,
            time: TimestampMs::new(ms),
        }
    }

    fn gap(ms: i64) -> Latest {
        Latest::Gap {
            time: TimestampMs::new(ms),
        }
    }

    #[test]
    fn the_first_entry_always_becomes_the_latest() {
        for candidate in [value(Origin::Live, 5), value(Origin::Backfill, 5), gap(5)] {
            assert!(replaces_latest(None, &candidate));
        }
    }

    #[test]
    fn a_gap_always_replaces_the_latest() {
        for current in [
            value(Origin::Live, 100),
            value(Origin::Backfill, 100),
            gap(100),
        ] {
            // Even one with an older time than the current latest.
            assert!(replaces_latest(Some(&current), &gap(1)));
            assert!(replaces_latest(Some(&current), &gap(200)));
        }
    }

    #[test]
    fn a_live_value_always_replaces_the_latest() {
        for current in [
            value(Origin::Live, 100),
            value(Origin::Backfill, 100),
            gap(100),
        ] {
            assert!(replaces_latest(Some(&current), &value(Origin::Live, 1)));
            assert!(replaces_latest(Some(&current), &value(Origin::Live, 200)));
        }
    }

    #[test]
    fn a_backfilled_or_operator_value_never_rewinds_the_latest() {
        for late in [Origin::Backfill, Origin::Operator] {
            for current in [
                value(Origin::Live, 100),
                value(Origin::Backfill, 100),
                value(Origin::Operator, 100),
                gap(100),
            ] {
                assert!(!replaces_latest(Some(&current), &value(late, 99)));
                assert!(replaces_latest(Some(&current), &value(late, 100)));
                assert!(replaces_latest(Some(&current), &value(late, 101)));
            }
        }
    }

    #[test]
    fn origin_names_are_live_backfill_operator() {
        assert_eq!(Origin::Live.as_str(), "live");
        assert_eq!(Origin::Backfill.as_str(), "backfill");
        assert_eq!(Origin::Operator.as_str(), "operator");
    }

    #[test]
    fn a_value_recovered_for_a_gap_does_not_replace_the_gap() {
        // The gap was detected at 100; the value is from inside it.
        assert!(!replaces_latest(
            Some(&gap(100)),
            &value(Origin::Backfill, 50)
        ));
    }

    #[test]
    fn mapping_version_wraps_the_bundle_number() {
        assert_eq!(MappingVersion::new(7).get(), 7);
    }

    #[test]
    fn floats_round_trip_through_json_and_stay_short() {
        for v in [
            21.5f64,
            1e300,
            -1e-300,
            0.1,
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            5e-324,
            1e21,
            9.99e20,
            1e-7,
            1e-8,
            123_456_789.125,
        ] {
            let d = decode(PayloadEncoding::F64Be, &v.to_be_bytes());
            let parsed: Value = serde_json::from_str(&d.json).unwrap();
            assert_eq!(parsed.as_f64(), Some(v), "{}", d.json);
            assert!(d.json.len() < 30, "{}", d.json);
        }
        for v in [f32::MAX, f32::MIN_POSITIVE, 1e-8f32, 0.1f32, 16_777_216.0] {
            let d = decode(PayloadEncoding::F32Be, &v.to_be_bytes());
            let parsed: Value = serde_json::from_str(&d.json).unwrap();
            assert_eq!(parsed.as_f64().map(|x| x as f32), Some(v), "{}", d.json);
            assert!(d.json.len() < 30, "{}", d.json);
        }
    }

    #[test]
    fn exponent_form_starts_at_1e21_and_below_1e_7() {
        for (v, want) in [
            (1e21f64, "1e21"),
            (9.99e20, "999000000000000000000"),
            (-1e22, "-1e22"),
            (1e-7, "0.0000001"),
            (1e-8, "1e-8"),
            (f64::MAX, "1.7976931348623157e308"),
        ] {
            assert_eq!(decode(PayloadEncoding::F64Be, &v.to_be_bytes()).json, want);
        }
        assert_eq!(
            decode(PayloadEncoding::F32Be, &f32::MAX.to_be_bytes()).json,
            "3.4028235e38"
        );
    }
}
