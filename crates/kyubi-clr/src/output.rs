//! The outbound half of the CLR (hole 60, docs/designs/output-formats.md): one output record
//! read from the sealed log, one write profile (data) that says how each field and each value
//! kind is written, and three sealed output forms only this module can build. A transport sends
//! what it is given; it never renders a value or builds a body itself.
//!
//! - [`EncodedMessage`]: bytes plus the audit set, for message transports (Kafka, MQTT JSON,
//!   webhook and REST).
//! - [`TypedRow`]: named typed cells, for schema-bound targets (SQL, Parquet, InfluxDB) whose
//!   own driver writes the cells.
//! - [`MetricList`]: metrics with their Sparkplug datatype and properties; framing, births and
//!   sequence numbers stay in the Sparkplug session code.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use kyubi_core::{Envelope, LogId, PayloadEncoding, ScalarValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::seal::Typed;

/// The value a sealed payload holds, read back exactly: the inverse of [`crate::seal::seal`].
/// Every payload encoding reads back, the JSON and opaque-bytes kinds included.
///
/// # Errors
/// The bytes are not a payload of that encoding (wrong width, a boolean byte other than 0 or 1,
/// text that is not UTF-8).
pub fn typed_from_sealed(encoding: PayloadEncoding, bytes: &[u8]) -> Result<Typed, Error> {
    fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], Error> {
        bytes
            .try_into()
            .map_err(|_| Error::Wire("payload width does not match its encoding"))
    }
    fn text(bytes: &[u8]) -> Result<String, Error> {
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::Wire("text payload is not UTF-8"))
    }
    use PayloadEncoding as E;
    Ok(match encoding {
        E::Bool => match fixed::<1>(bytes)? {
            [0] => Typed::Bool(false),
            [1] => Typed::Bool(true),
            _ => return Err(Error::Wire("a boolean payload is 0 or 1")),
        },
        E::I8 => Typed::I8(i8::from_be_bytes(fixed(bytes)?)),
        E::U8 => Typed::U8(u8::from_be_bytes(fixed(bytes)?)),
        E::I16Be => Typed::I16(i16::from_be_bytes(fixed(bytes)?)),
        E::U16Be => Typed::U16(u16::from_be_bytes(fixed(bytes)?)),
        E::I32Be => Typed::I32(i32::from_be_bytes(fixed(bytes)?)),
        E::U32Be => Typed::U32(u32::from_be_bytes(fixed(bytes)?)),
        E::I64Be => Typed::I64(i64::from_be_bytes(fixed(bytes)?)),
        E::U64Be => Typed::U64(u64::from_be_bytes(fixed(bytes)?)),
        E::F32Be => Typed::F32(f32::from_be_bytes(fixed(bytes)?)),
        E::F64Be => Typed::F64(f64::from_be_bytes(fixed(bytes)?)),
        E::Utf8 => Typed::Utf8(text(bytes)?),
        E::Json => Typed::Json(text(bytes)?),
        E::Bytes => Typed::Bytes(bytes.to_vec()),
    })
}

/// The signed contract an output record is written under: carried in every message or row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractRef {
    /// The output's contract name.
    pub name: String,
    /// Its signed version.
    pub version: u64,
}

/// One record as every output sees it: the reading's typed value, the resolved context fields,
/// the log identity and the contract it is written under. Built once per sealed record.
#[derive(Debug, Clone)]
pub struct OutputRecord {
    /// Record kind code (reading, context, gap, other).
    pub kind: u8,
    /// Immutable site identity.
    pub site: String,
    /// The site's signed name, when one was signed.
    pub site_name: Option<String>,
    /// Complete log name.
    pub log_name: String,
    /// The log's genesis identity.
    pub log: String,
    /// Position in the log.
    pub position: u64,
    /// The record's own hash, hex.
    pub hash: String,
    /// The sealed envelope bytes, exactly.
    pub evidence: Vec<u8>,
    /// Device clock, never replaced by receipt time.
    pub source_time_ms: Option<i64>,
    /// Host receipt clock.
    pub observed_time_ms: Option<i64>,
    /// Device identity.
    pub device: Option<String>,
    /// Native point address.
    pub point: Option<String>,
    /// Stable channel identity.
    pub point_id: Option<String>,
    /// The reading's value, typed; `None` when the record carries none.
    pub value: Option<Typed>,
    /// Quality class code.
    pub quality: Option<u8>,
    /// Native status bits.
    pub native_status: Option<u32>,
    /// Engineering unit.
    pub unit: Option<String>,
    /// The sealed context set, when this record carries one.
    pub context: Option<kyubi_context_contract::context_rows::Snapshot>,
    /// The contract this record is written under.
    pub contract: ContractRef,
}

impl OutputRecord {
    /// The record of `envelope` in `log`, written under `contract`.
    ///
    /// A self-describing source's sample document (a JSON payload in the sample shape) gives its
    /// own typed value, time, quality and unit: one value rule for every output (hole 58).
    ///
    /// # Errors
    /// The record's site is unknown, its observation does not open, its context does not open,
    /// or its payload does not read back as its encoding.
    pub fn from_envelope(
        log: &LogId,
        envelope: &Envelope,
        contract: ContractRef,
    ) -> Result<Self, Error> {
        let site = envelope
            .site(log)
            .map_err(|_| Error::Wire("the record's site is unknown to this reader"))?
            .to_string();
        let context = envelope
            .open::<kyubi_context_contract::context_rows::Snapshot>()
            .transpose()
            .map_err(|_| Error::Wire("the record's context does not open"))?;
        let mut record = Self {
            kind: envelope.record().kind().code(),
            site,
            site_name: None,
            log_name: log.to_string(),
            log: log.genesis().to_string(),
            position: envelope.id().get(),
            hash: envelope.hash().to_string(),
            evidence: envelope.to_bytes(),
            source_time_ms: None,
            observed_time_ms: None,
            device: None,
            point: None,
            point_id: None,
            value: None,
            quality: None,
            native_status: None,
            unit: None,
            context,
            contract,
        };
        let reading = kyubi_observation_contract::latest(envelope.record())
            .map_err(|_| Error::Wire("the record's observation does not open"))?;
        if let Some(v) = reading {
            record.source_time_ms = v.t_origin.map(|t| t.get());
            record.observed_time_ms = Some(v.t_wall.get());
            record.device = Some(v.channel.device.to_string());
            record.point = Some(v.channel.address.to_string());
            record.point_id = Some(v.channel.id().to_string());
            record.quality = v.source_quality.map(|q| q.class.code());
            record.native_status = v.source_quality.and_then(|q| q.native);
            let bytes = v.payload.as_bytes();
            if v.channel.encoding == PayloadEncoding::Json
                && let Some(sample) = kyubi_adapter_contract::sample_reading::read(bytes)
            {
                use kyubi_adapter_contract::sample_reading::Value as V;
                record.source_time_ms = record.source_time_ms.or(sample.time_ms);
                record.quality = record.quality.or(sample.quality);
                record.unit = sample.unit;
                record.value = Some(match sample.value {
                    V::Scalar(ScalarValue::Signed(x)) => Typed::I64(x),
                    V::Scalar(ScalarValue::Unsigned(x)) => Typed::U64(x),
                    V::Scalar(ScalarValue::Boolean(x)) => Typed::Bool(x),
                    V::Scalar(ScalarValue::Float32(x)) => Typed::F32(x),
                    V::Scalar(ScalarValue::Float64(x)) => Typed::F64(x),
                    V::Text(x) => Typed::Utf8(x),
                    V::Json(x) => Typed::Json(x),
                });
            } else {
                record.value = Some(typed_from_sealed(v.channel.encoding, bytes)?);
            }
        }
        Ok(record)
    }

    /// The same record carrying the site's signed name.
    #[must_use]
    pub fn named(mut self, site_name: Option<&str>) -> Self {
        self.site_name = site_name.map(str::to_owned);
        self
    }
}

/// A part of the output record a profile field writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Site identity.
    Site,
    /// Site's signed name.
    SiteName,
    /// Log genesis identity.
    Log,
    /// Log name.
    LogName,
    /// Position in the log.
    Position,
    /// Record hash.
    Hash,
    /// The sealed envelope, as text the profile chooses (bytes rule).
    Evidence,
    /// Record kind code.
    Kind,
    /// Device clock.
    SourceTime,
    /// Host receipt clock.
    ObservedTime,
    /// Device clock, else receipt clock.
    Time,
    /// Device identity.
    Device,
    /// Native point address.
    Point,
    /// Stable channel identity.
    PointId,
    /// The value.
    Value,
    /// The value's kind name.
    ValueKind,
    /// Quality class code.
    Quality,
    /// Native status bits.
    NativeStatus,
    /// Engineering unit.
    Unit,
    /// Contract name.
    Contract,
    /// Contract version.
    ContractVersion,
}

/// How large integers are written in a text format whose readers keep 53-bit numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LargeIntegers {
    /// As numbers, whatever their size.
    Number,
    /// As text beyond ±2^53.
    Text,
}

/// How opaque bytes are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BytesRule {
    /// Standard base64.
    Base64,
    /// Lower-case hex.
    Hex,
    /// Not written: the reading is refused and recorded as a loss at signing.
    Refuse,
}

/// How a JSON value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonRule {
    /// As a JSON value in a JSON format (text cell elsewhere).
    Embed,
    /// As text holding the JSON.
    Text,
}

/// The value rules of a write profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueRules {
    /// Large integers (JSON-like formats only).
    pub large_integers: LargeIntegers,
    /// With `large_integers = "text"`: integers beyond ±2^bits are written as text (53 for
    /// readers that keep IEEE doubles, as JavaScript does).
    pub safe_integer_bits: u32,
    /// Opaque bytes.
    pub bytes: BytesRule,
    /// JSON values.
    pub json: JsonRule,
}

/// One field a profile writes: its output name (a dotted path nests in JSON) and the record part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldRule {
    /// The output name.
    pub name: String,
    /// The record part written there.
    pub part: Part,
}

/// The output form a profile produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// A JSON document per record ([`EncodedMessage`]).
    Json,
    /// Named typed cells ([`TypedRow`]).
    Row,
    /// Sparkplug metrics ([`MetricList`]).
    Sparkplug,
}

/// Sparkplug datatype codes per value kind, and quality property values per quality class: data,
/// so the codes live in the profile, not in code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SparkplugRules {
    /// Value kind name → Sparkplug datatype code.
    pub datatypes: BTreeMap<String, u32>,
    /// Quality class code (as text: TOML keys are text) → the Int32 `Quality` property value.
    pub quality: BTreeMap<String, i32>,
    /// The Sparkplug datatype code of an Int32 property.
    pub int32: u32,
    /// The name of the quality property.
    pub quality_property: String,
}

/// A write profile: how one output format writes a record. Data, versioned, fingerprinted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteProfile {
    /// Profile id.
    pub id: String,
    /// Released version.
    pub version: u64,
    /// What the screens show.
    pub label: String,
    /// The output form.
    pub family: Family,
    /// Value rules.
    pub values: ValueRules,
    /// Sparkplug codes (family `sparkplug` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sparkplug: Option<SparkplugRules>,
    /// Fields, in output order.
    #[serde(rename = "field")]
    pub fields: Vec<FieldRule>,
}

/// Bounds on a write profile and on one encoded record.
#[derive(Debug, Clone, Copy)]
pub struct OutputLimits {
    /// Most fields a profile may declare.
    pub max_fields: usize,
    /// Most nesting levels of a dotted field name.
    pub max_depth: usize,
    /// Most bytes of a profile document.
    pub max_profile_bytes: usize,
    /// Most bytes of one encoded record.
    pub max_record_bytes: usize,
}

/// A loaded, checked, compiled write profile. Compiled once per signed contract.
#[derive(Debug, Clone)]
pub struct Compiled {
    profile: WriteProfile,
    digest: String,
    tree: Vec<Node>,
    limits: OutputLimits,
}

#[derive(Debug, Clone)]
enum Node {
    Leaf(String, Part),
    Object(String, Vec<Node>),
}

impl Compiled {
    /// Load and compile a profile document.
    ///
    /// # Errors
    /// Malformed, over its bounds, a field name empty or repeated, a nesting conflict (a name
    /// both a leaf and an object), or a Sparkplug profile without its codes.
    pub fn load(bytes: &[u8], limits: OutputLimits) -> Result<Self, Error> {
        if bytes.len() > limits.max_profile_bytes {
            return Err(Error::Budget("write profile bytes"));
        }
        let text =
            std::str::from_utf8(bytes).map_err(|_| Error::Document("profile is not UTF-8"))?;
        let profile: WriteProfile =
            toml::from_str(text).map_err(|_| Error::Document("write profile does not read"))?;
        Self::new(profile, limits)
    }

    /// Compile a profile.
    ///
    /// # Errors
    /// As [`Compiled::load`].
    pub fn new(profile: WriteProfile, limits: OutputLimits) -> Result<Self, Error> {
        if profile.fields.is_empty() {
            return Err(Error::Document("a write profile writes at least one field"));
        }
        if profile.fields.len() > limits.max_fields {
            return Err(Error::Budget("write profile fields"));
        }
        if profile.family == Family::Sparkplug && profile.sparkplug.is_none() {
            return Err(Error::Document(
                "a Sparkplug profile names its datatype codes",
            ));
        }
        let mut tree = Vec::new();
        for field in &profile.fields {
            let path: Vec<&str> = if profile.family == Family::Json {
                field.name.split('.').collect()
            } else {
                vec![field.name.as_str()]
            };
            if path.iter().any(|p| p.is_empty()) {
                return Err(Error::Document("a field name has an empty part"));
            }
            if path.len() > limits.max_depth {
                return Err(Error::Budget("write profile nesting"));
            }
            insert(&mut tree, &path, field.part)?;
        }
        let canonical = serde_json::to_vec(&profile)
            .map_err(|_| Error::Document("write profile does not serialise"))?;
        let digest = hex(&Sha256::digest(&canonical));
        Ok(Self {
            profile,
            digest,
            tree,
            limits,
        })
    }

    /// The profile.
    pub fn profile(&self) -> &WriteProfile {
        &self.profile
    }

    /// The fingerprint of the profile's canonical form (parsed, not file bytes: the same on
    /// every platform).
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// `<id>@<version>`, the `kyubi-format` audit value.
    pub fn cite(&self) -> String {
        format!("{}@{}", self.profile.id, self.profile.version)
    }
}

fn insert(nodes: &mut Vec<Node>, path: &[&str], part: Part) -> Result<(), Error> {
    let (head, rest) = path
        .split_first()
        .ok_or(Error::Document("empty field name"))?;
    let at = nodes.iter().position(|n| match n {
        Node::Leaf(name, _) | Node::Object(name, _) => name == head,
    });
    if rest.is_empty() {
        if at.is_some() {
            return Err(Error::Collision(format!("field {head} is written twice")));
        }
        nodes.push(Node::Leaf((*head).to_owned(), part));
        return Ok(());
    }
    match at {
        Some(i) => match &mut nodes[i] {
            Node::Object(_, children) => insert(children, rest, part),
            Node::Leaf(..) => Err(Error::Collision(format!(
                "field {head} is both a value and an object"
            ))),
        },
        None => {
            let mut children = Vec::new();
            insert(&mut children, rest, part)?;
            nodes.push(Node::Object((*head).to_owned(), children));
            Ok(())
        }
    }
}

/// The name of a value's kind, as profiles and losses name it.
pub fn kind_name(value: &Typed) -> &'static str {
    match value {
        Typed::Bool(_) => "bool",
        Typed::I8(_) => "i8",
        Typed::U8(_) => "u8",
        Typed::I16(_) => "i16",
        Typed::U16(_) => "u16",
        Typed::I32(_) => "i32",
        Typed::U32(_) => "u32",
        Typed::I64(_) => "i64",
        Typed::U64(_) => "u64",
        Typed::F32(_) => "f32",
        Typed::F64(_) => "f64",
        Typed::Utf8(_) => "text",
        Typed::Json(_) => "json",
        Typed::Bytes(_) => "bytes",
    }
}

/// The audit set every transport carries where it has headers, properties, columns or metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audit {
    /// The log's genesis identity (`kyubi-log`).
    pub log: String,
    /// The record's position (`kyubi-position`).
    pub position: u64,
    /// The record's hash (`kyubi-hash`).
    pub hash: String,
    /// The write profile, `<id>@<version>` (`kyubi-format`).
    pub format: String,
    /// The contract, `<name>@<version>` (`kyubi-contract`).
    pub contract: String,
}

impl Audit {
    fn of(record: &OutputRecord, profile: &Compiled) -> Self {
        Self {
            log: record.log.clone(),
            position: record.position,
            hash: record.hash.clone(),
            format: profile.cite(),
            contract: format!("{}@{}", record.contract.name, record.contract.version),
        }
    }

    /// The audit set as (header name, value) pairs, in a fixed order.
    pub fn headers(&self) -> [(&'static str, String); 5] {
        [
            ("kyubi-log", self.log.clone()),
            ("kyubi-position", self.position.to_string()),
            ("kyubi-hash", self.hash.clone()),
            ("kyubi-format", self.format.clone()),
            ("kyubi-contract", self.contract.clone()),
        ]
    }
}

/// Why a record was not written: the loss recorded against the output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The profile refuses this value kind (a recorded loss at signing).
    #[error("this format does not carry {0} values")]
    Kind(&'static str),
    /// The profile is not of the form asked for.
    #[error("this profile writes {0:?}, not the form asked for")]
    Family(Family),
    /// The encoded record is over its bound.
    #[error("one record is {0} bytes, over the bound of {1}")]
    TooLarge(usize, usize),
}

/// Bytes plus the audit set: only [`encode_message`] builds one.
#[derive(Debug, Clone)]
pub struct EncodedMessage {
    bytes: Vec<u8>,
    audit: Audit,
}

impl EncodedMessage {
    /// The encoded record.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// The audit set to carry beside it.
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
}

/// A typed cell of a [`TypedRow`].
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// No value.
    Null,
    /// Boolean.
    Bool(bool),
    /// Signed integer.
    I64(i64),
    /// Unsigned integer, exact through u64::MAX.
    U64(u64),
    /// Finite float.
    F64(f64),
    /// Text.
    Text(String),
}

/// Named typed cells plus the audit set: only [`encode_row`] builds one.
#[derive(Debug, Clone)]
pub struct TypedRow {
    cells: Vec<(String, Cell)>,
    audit: Audit,
}

impl TypedRow {
    /// The cells, in profile order.
    pub fn cells(&self) -> &[(String, Cell)] {
        &self.cells
    }
    /// The audit set (written as columns or metadata by the target).
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
}

/// One Sparkplug metric: name, datatype code, typed value and properties.
#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    /// Metric name.
    pub name: String,
    /// Sparkplug datatype code, from the profile.
    pub datatype: u32,
    /// The value.
    pub value: Cell,
    /// Properties: name, datatype code, value.
    pub properties: Vec<(String, u32, Cell)>,
}

/// Sparkplug metrics plus the audit set: only [`encode_metrics`] builds one.
#[derive(Debug, Clone)]
pub struct MetricList {
    metrics: Vec<Metric>,
    audit: Audit,
}

impl MetricList {
    /// The metrics.
    pub fn metrics(&self) -> &[Metric] {
        &self.metrics
    }
    /// The audit set.
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
}

fn bytes_text(rule: BytesRule, bytes: &[u8]) -> Result<String, Refused> {
    match rule {
        BytesRule::Base64 => Ok(base64(bytes)),
        BytesRule::Hex => Ok(hex(bytes)),
        BytesRule::Refuse => Err(Refused::Kind("bytes")),
    }
}

/// A value as a typed cell, under the profile's rules. Non-finite floats carry no value.
fn cell(value: Option<&Typed>, rules: &ValueRules) -> Result<Cell, Refused> {
    Ok(match value {
        None => Cell::Null,
        Some(v) => match v {
            Typed::Bool(x) => Cell::Bool(*x),
            Typed::I8(x) => Cell::I64(i64::from(*x)),
            Typed::I16(x) => Cell::I64(i64::from(*x)),
            Typed::I32(x) => Cell::I64(i64::from(*x)),
            Typed::I64(x) => Cell::I64(*x),
            Typed::U8(x) => Cell::U64(u64::from(*x)),
            Typed::U16(x) => Cell::U64(u64::from(*x)),
            Typed::U32(x) => Cell::U64(u64::from(*x)),
            Typed::U64(x) => Cell::U64(*x),
            Typed::F32(x) if x.is_finite() => Cell::F64(f64::from(*x)),
            Typed::F64(x) if x.is_finite() => Cell::F64(*x),
            Typed::F32(_) | Typed::F64(_) => Cell::Null,
            Typed::Utf8(x) | Typed::Json(x) => Cell::Text(x.clone()),
            Typed::Bytes(x) => Cell::Text(bytes_text(rules.bytes, x)?),
        },
    })
}

fn part_cell(record: &OutputRecord, part: Part, rules: &ValueRules) -> Result<Cell, Refused> {
    let text = |v: &Option<String>| v.clone().map_or(Cell::Null, Cell::Text);
    let time = |v: Option<i64>| v.map_or(Cell::Null, Cell::I64);
    Ok(match part {
        Part::Site => Cell::Text(record.site.clone()),
        Part::SiteName => text(&record.site_name),
        Part::Log => Cell::Text(record.log.clone()),
        Part::LogName => Cell::Text(record.log_name.clone()),
        Part::Position => Cell::U64(record.position),
        Part::Hash => Cell::Text(record.hash.clone()),
        Part::Evidence => Cell::Text(bytes_text(rules.bytes, &record.evidence)?),
        Part::Kind => Cell::U64(u64::from(record.kind)),
        Part::SourceTime => time(record.source_time_ms),
        Part::ObservedTime => time(record.observed_time_ms),
        Part::Time => time(record.source_time_ms.or(record.observed_time_ms)),
        Part::Device => text(&record.device),
        Part::Point => text(&record.point),
        Part::PointId => text(&record.point_id),
        Part::Value => cell(record.value.as_ref(), rules)?,
        Part::ValueKind => record
            .value
            .as_ref()
            .map_or(Cell::Null, |v| Cell::Text(kind_name(v).to_owned())),
        Part::Quality => record
            .quality
            .map_or(Cell::Null, |q| Cell::U64(u64::from(q))),
        Part::NativeStatus => record
            .native_status
            .map_or(Cell::Null, |s| Cell::U64(u64::from(s))),
        Part::Unit => text(&record.unit),
        Part::Contract => Cell::Text(record.contract.name.clone()),
        Part::ContractVersion => Cell::U64(record.contract.version),
    })
}

/// The largest integer written as a number under `large_integers = "text"`.
fn safe(rules: &ValueRules) -> u64 {
    1u64.checked_shl(rules.safe_integer_bits)
        .unwrap_or(u64::MAX)
}

fn write_json_cell(out: &mut Vec<u8>, cell: &Cell, rules: &ValueRules) {
    let quote = |out: &mut Vec<u8>, s: &str| {
        // serde_json escapes exactly; writing a &str never fails.
        let _ = serde_json::to_writer(&mut *out, s);
    };
    match cell {
        Cell::Null => out.extend_from_slice(b"null"),
        Cell::Bool(true) => out.extend_from_slice(b"true"),
        Cell::Bool(false) => out.extend_from_slice(b"false"),
        Cell::I64(x) => {
            if rules.large_integers == LargeIntegers::Text && x.unsigned_abs() > safe(rules) {
                quote(out, &x.to_string());
            } else {
                out.extend_from_slice(x.to_string().as_bytes());
            }
        }
        Cell::U64(x) => {
            if rules.large_integers == LargeIntegers::Text && *x > safe(rules) {
                quote(out, &x.to_string());
            } else {
                out.extend_from_slice(x.to_string().as_bytes());
            }
        }
        Cell::F64(x) => {
            let mut s = String::new();
            let _ = write!(s, "{x:?}");
            out.extend_from_slice(s.as_bytes());
        }
        Cell::Text(s) => quote(out, s),
    }
}

fn write_nodes(
    out: &mut Vec<u8>,
    nodes: &[Node],
    record: &OutputRecord,
    rules: &ValueRules,
) -> Result<(), Refused> {
    out.push(b'{');
    for (i, node) in nodes.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        match node {
            Node::Leaf(name, part) => {
                let _ = serde_json::to_writer(&mut *out, name);
                out.push(b':');
                let embedded = match (part, record.value.as_ref(), rules.json) {
                    (Part::Value, Some(Typed::Json(doc)), JsonRule::Embed) => {
                        serde_json::from_str::<&serde_json::value::RawValue>(doc)
                            .ok()
                            .map(|raw| raw.get().to_owned())
                    }
                    _ => None,
                };
                match embedded {
                    // A sealed JSON value is embedded as it is; one that does not parse stays text.
                    Some(raw) => out.extend_from_slice(raw.as_bytes()),
                    None => write_json_cell(out, &part_cell(record, *part, rules)?, rules),
                }
            }
            Node::Object(name, children) => {
                let _ = serde_json::to_writer(&mut *out, name);
                out.push(b':');
                write_nodes(out, children, record, rules)?;
            }
        }
    }
    out.push(b'}');
    Ok(())
}

/// The record as one JSON message, under a `json` profile.
///
/// # Errors
/// The profile is not a `json` profile, refuses the value's kind, or the record is over its bound.
pub fn encode_message(
    record: &OutputRecord,
    profile: &Compiled,
) -> Result<EncodedMessage, Refused> {
    if profile.profile.family != Family::Json {
        return Err(Refused::Family(profile.profile.family));
    }
    let mut bytes = Vec::with_capacity(256);
    write_nodes(&mut bytes, &profile.tree, record, &profile.profile.values)?;
    if bytes.len() > profile.limits.max_record_bytes {
        return Err(Refused::TooLarge(
            bytes.len(),
            profile.limits.max_record_bytes,
        ));
    }
    Ok(EncodedMessage {
        bytes,
        audit: Audit::of(record, profile),
    })
}

/// The record as named typed cells, under a `row` profile.
///
/// # Errors
/// The profile is not a `row` profile, or refuses the value's kind.
pub fn encode_row(record: &OutputRecord, profile: &Compiled) -> Result<TypedRow, Refused> {
    if profile.profile.family != Family::Row {
        return Err(Refused::Family(profile.profile.family));
    }
    let rules = &profile.profile.values;
    let cells = profile
        .profile
        .fields
        .iter()
        .map(|f| Ok((f.name.clone(), part_cell(record, f.part, rules)?)))
        .collect::<Result<Vec<_>, Refused>>()?;
    Ok(TypedRow {
        cells,
        audit: Audit::of(record, profile),
    })
}

/// The record as Sparkplug metrics, under a `sparkplug` profile: one metric per field, the value
/// field carrying the value's datatype and the Int32 quality property.
///
/// # Errors
/// The profile is not a `sparkplug` profile, has no datatype code for the value's kind, or
/// refuses it.
pub fn encode_metrics(record: &OutputRecord, profile: &Compiled) -> Result<MetricList, Refused> {
    let (Family::Sparkplug, Some(sp)) =
        (profile.profile.family, profile.profile.sparkplug.as_ref())
    else {
        return Err(Refused::Family(profile.profile.family));
    };
    let rules = &profile.profile.values;
    let mut metrics = Vec::new();
    for field in &profile.profile.fields {
        let value = part_cell(record, field.part, rules)?;
        let kind = if field.part == Part::Value {
            record.value.as_ref().map_or("text", kind_name)
        } else {
            match value {
                Cell::Bool(_) => "bool",
                Cell::I64(_) => "i64",
                Cell::U64(_) => "u64",
                Cell::F64(_) => "f64",
                Cell::Null | Cell::Text(_) => "text",
            }
        };
        let datatype = *sp
            .datatypes
            .get(kind)
            .ok_or(Refused::Kind(kind_name_static(kind)))?;
        let mut properties = Vec::new();
        if field.part == Part::Value
            && let Some(q) = record.quality.and_then(|q| sp.quality.get(&q.to_string()))
        {
            properties.push((
                sp.quality_property.clone(),
                sp.int32,
                Cell::I64(i64::from(*q)),
            ));
        }
        metrics.push(Metric {
            name: field.name.clone(),
            datatype,
            value,
            properties,
        });
    }
    Ok(MetricList {
        metrics,
        audit: Audit::of(record, profile),
    })
}

fn kind_name_static(kind: &str) -> &'static str {
    const KINDS: [&str; 14] = [
        "bool", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64", "text", "json",
        "bytes",
    ];
    KINDS.into_iter().find(|k| *k == kind).unwrap_or("unknown")
}

fn hex(bytes: &[u8]) -> String {
    kyubi_fs::hex::encode(bytes)
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let index = |shift: u32| char::from(TABLE[((n >> shift) & 63) as usize]);
        out.push(index(18));
        out.push(index(12));
        out.push(if chunk.len() > 1 { index(6) } else { '=' });
        out.push(if chunk.len() > 2 { index(0) } else { '=' });
    }
    out
}
