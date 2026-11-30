//! The outbound half of the CLR (hole 60; the profile format is context/formats/README.md, the
//! row rules docs/designs/output-tables.md): one output record read from the sealed log, one
//! write profile (data) that says how each field and each value kind is written, and three
//! sealed output forms only this module can build. A transport sends what it is given; it never
//! renders a value, builds a body or reads the record itself.
//!
//! - [`EncodedMessage`]: bytes, the addressing values and the audit set, for message transports
//!   (Kafka, MQTT JSON, webhook and REST).
//! - [`TypedRow`]: named cells of a fixed declared type and role, for schema-bound targets (SQL,
//!   Parquet, InfluxDB) whose own driver writes the cells; it says which shape (readings or
//!   context) and which table it is.
//! - [`MetricList`]: metrics with their Sparkplug datatype name, source time and properties;
//!   framing, births and sequence numbers stay in the Sparkplug session code, which maps the
//!   datatype names to their codes (one table, `kyubi_sparkplug::DataType`, whose names and the
//!   kinds they carry are injected through [`Formats::with_sparkplug_datatypes`] and checked when
//!   a profile loads).
//!
//! Only a reading or a context set is written; any other record is refused as a recorded loss
//! ([`Refused::Kind`] `"record"`), never encoded as nulls.
//!
//! Only this module builds a record, an audit set or a metric. Each example below names every
//! field with its exact type, so it fails only because the fields are private:
//!
//! ```compile_fail
//! let _ = kyubi_clr::output::Audit {
//!     log: String::new(),
//!     position: 1_u64,
//!     hash: String::new(),
//!     format: String::new(),
//!     contract: String::new(),
//! };
//! ```
//!
//! ```compile_fail
//! let _ = kyubi_clr::output::Metric {
//!     name: String::new(),
//!     datatype: None::<String>,
//!     value: kyubi_clr::output::Cell::Bool(true),
//!     timestamp_ms: None::<i64>,
//!     alias: None::<u64>,
//!     is_null: false,
//!     properties: Vec::<kyubi_clr::output::Property>::new(),
//! };
//! ```
//!
//! ```compile_fail
//! use kyubi_clr::output::{ContextIndex, ContractRef, OutputRecord, Shape};
//! fn build(
//!     envelope: kyubi_core::Envelope,
//!     index: std::sync::Arc<ContextIndex>,
//!     contract: ContractRef,
//! ) -> OutputRecord {
//!     OutputRecord {
//!         shape: Some(Shape::Reading),
//!         kind: 0_u8,
//!         site: String::new(),
//!         site_name: None::<String>,
//!         log_name: String::new(),
//!         log: String::new(),
//!         position: 1_u64,
//!         hash: String::new(),
//!         envelope,
//!         source_time_ms: None::<i64>,
//!         observed_time_ms: None::<i64>,
//!         device: None::<String>,
//!         point: None::<String>,
//!         point_id: None::<String>,
//!         value: None::<kyubi_clr::seal::Typed>,
//!         quality: None::<u8>,
//!         native_status: None::<u32>,
//!         unit: None::<String>,
//!         sample_key: None::<String>,
//!         status: Vec::<String>::new(),
//!         quality_refused: false,
//!         message_count: 0_u64,
//!         context: None::<kyubi_context_contract::context_rows::Snapshot>,
//!         index: Ok::<_, &'static str>(index),
//!         contract,
//!     }
//! }
//! ```
//!
//! A profile is compiled only through [`Formats`] (limits, languages, context model and codec
//! names from settings and packs):
//!
//! ```compile_fail
//! let formats = kyubi_clr::output::Formats::new("", std::path::Path::new("")).unwrap();
//! let _ = kyubi_clr::output::Compiled::load(b"", &formats);
//! ```
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kyubi_adapter_contract::sample_reading::Sources;
use kyubi_context_contract::context_rows::{Definition, Snapshot};
use kyubi_core::{Envelope, Hash32, LogId, PayloadEncoding, QualityClass, ScalarValue, SeqId};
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

/// The confirmed context a reading's fields are resolved from: every thing of one context
/// snapshot by (entity, id), and each entity's reference attributes.
#[derive(Debug, Clone, Default)]
pub struct ContextIndex {
    things: BTreeMap<(String, String), BTreeMap<String, Option<String>>>,
    references: BTreeMap<String, BTreeMap<String, String>>,
}

impl ContextIndex {
    /// The index of one context snapshot.
    pub fn of(snapshot: &Snapshot) -> Self {
        Self {
            things: snapshot
                .things
                .iter()
                .map(|t| ((t.entity.clone(), t.id.clone()), t.fields.clone()))
                .collect(),
            references: snapshot
                .schema
                .iter()
                .map(|(entity, d)| (entity.clone(), d.references.clone()))
                .collect(),
        }
    }

    /// The value at `path` (reference attributes, then one attribute; `id` names the thing's
    /// identity) from the thing `id` of `entity`; why not, when a step is absent.
    fn resolve(&self, entity: &str, id: &str, path: &str) -> Result<String, &'static str> {
        let mut entity = entity.to_owned();
        let mut id = id.to_owned();
        let mut steps = path.split('.').peekable();
        let mut first = true;
        while let Some(step) = steps.next() {
            let fields = self
                .things
                .get(&(entity.clone(), id.clone()))
                .ok_or(if first {
                    "the point is not in the context in force"
                } else {
                    "a referenced thing is not in the context in force"
                })?;
            first = false;
            if steps.peek().is_none() {
                return if step == "id" {
                    Ok(id)
                } else {
                    fields
                        .get(step)
                        .cloned()
                        .flatten()
                        .ok_or("the context attribute is not set")
                };
            }
            let target = self
                .references
                .get(&entity)
                .and_then(|r| r.get(step))
                .ok_or("the context in force declares no such reference")?
                .clone();
            id = fields
                .get(step)
                .cloned()
                .flatten()
                .ok_or("a reference on the context path is not set")?;
            entity = target;
        }
        Err("the context path is empty")
    }
}

/// The context in force: the index of the newest context record read, and where it was sealed.
#[derive(Debug, Clone)]
struct InForce {
    position: u64,
    index: Arc<ContextIndex>,
}

/// What reading a record needs besides the record: the context in force at its log position,
/// and which sources seal self-describing sample documents (data, not a guess from the shape).
///
/// Records are read in log order through one `ReadContext` per log: a context record read by
/// [`OutputRecord::from_envelope`] becomes the context in force for the readings after it (one
/// index is held, replaced by a newer one). A reading sealed before the context in force
/// resolves none of it: its context fields are recorded losses, never read-time context.
#[derive(Debug, Clone)]
pub struct ReadContext {
    log: LogId,
    in_force: Option<InForce>,
    given: Option<Given>,
    refused: Option<&'static str>,
    samples: Sources,
}

/// A context record given to a reader, not yet linked to the records it reads.
#[derive(Debug, Clone)]
struct Given {
    position: u64,
    hash: Hash32,
    index: Arc<ContextIndex>,
}

impl ReadContext {
    /// The reader of `log`'s records: no context yet, and the sample sources every read side
    /// shares (`Sources::shipped`, loaded once by the composition root and passed here).
    #[must_use]
    pub fn new(log: LogId, samples: Sources) -> Self {
        Self {
            log,
            in_force: None,
            given: None,
            refused: None,
            samples,
        }
    }

    /// The context record `envelope` of `log`, for a replay that starts after it: the only way
    /// to give a reader context besides reading the log. It is in force only once the log links
    /// to it: the first record this reader then reads is that record itself, or the one after
    /// it sealed with its hash as the previous one. Until then it resolves nothing; when the
    /// first record read does not link to it (another site's log, a hand-sealed record, a
    /// position the log does not have) it is dropped, never in force, and the readings read
    /// without context say why. It never blocks the log's own records.
    ///
    /// # Errors
    /// `log` is not this reader's log, the record is not a context record or does not open, a
    /// first record is not linked to `log`'s genesis, or a context at or after its position is
    /// already in force (a position claimed out of order).
    pub fn with_snapshot(mut self, log: &LogId, envelope: &Envelope) -> Result<Self, Error> {
        if *log != self.log {
            return Err(Error::Wire("the context record is from another log"));
        }
        let snapshot = envelope
            .open::<Snapshot>()
            .ok_or(Error::Wire("the record is not a context record"))?
            .map_err(|_| Error::Wire("the record's context does not open"))?;
        if envelope.id() == SeqId::FIRST && *envelope.prev_hash() != log.genesis() {
            return Err(Error::Wire("the context record is from another log"));
        }
        let position = envelope.id().get();
        if self
            .in_force
            .as_ref()
            .is_some_and(|f| f.position >= position)
        {
            return Err(Error::Wire(
                "a context at or after this position is already in force",
            ));
        }
        self.given = Some(Given {
            position,
            hash: *envelope.hash(),
            index: Arc::new(ContextIndex::of(&snapshot)),
        });
        Ok(self)
    }

    /// The first record read decides a given context: in force when `envelope` is it or links
    /// to it, dropped otherwise.
    fn link(&mut self, envelope: &Envelope) {
        let Some(given) = self.given.take() else {
            return;
        };
        let id = envelope.id().get();
        let linked = (id == given.position && *envelope.hash() == given.hash)
            || (id.checked_sub(1) == Some(given.position) && *envelope.prev_hash() == given.hash);
        if linked {
            self.in_force = Some(InForce {
                position: given.position,
                index: given.index,
            });
        } else {
            self.refused = Some("the context given to the reader does not link to its log");
        }
    }

    /// A context record read at `position`: in force from there when newer than the one held.
    fn sealed(&mut self, snapshot: &Snapshot, position: u64) {
        if self.in_force.as_ref().is_none_or(|f| f.position < position) {
            self.held(snapshot, position);
        }
    }

    fn held(&mut self, snapshot: &Snapshot, position: u64) {
        self.in_force = Some(InForce {
            position,
            index: Arc::new(ContextIndex::of(snapshot)),
        });
    }

    /// The context in force for a reading at `position`, or why there is none.
    fn at(&self, position: u64) -> Result<Arc<ContextIndex>, &'static str> {
        match &self.in_force {
            None => Err(self.refused.unwrap_or("no context is in force")),
            Some(f) if f.position >= position => {
                Err("the context in force at this position is not known")
            }
            Some(f) => Ok(Arc::clone(&f.index)),
        }
    }
}

/// One record as every output sees it: the reading's typed value, the context it resolves
/// against, the log identity and the contract it is written under. Built once per sealed record,
/// only by [`OutputRecord::from_envelope`]; read through its accessors.
#[derive(Debug, Clone)]
pub struct OutputRecord {
    shape: Option<Shape>,
    kind: u8,
    site: String,
    site_name: Option<String>,
    log_name: String,
    log: String,
    position: u64,
    hash: String,
    envelope: Envelope,
    source_time_ms: Option<i64>,
    observed_time_ms: Option<i64>,
    device: Option<String>,
    point: Option<String>,
    point_id: Option<String>,
    value: Option<Typed>,
    quality: Option<u8>,
    native_status: Option<u32>,
    unit: Option<String>,
    sample_key: Option<String>,
    status: Vec<String>,
    quality_refused: bool,
    message_count: u64,
    context: Option<Snapshot>,
    index: Result<Arc<ContextIndex>, &'static str>,
    contract: ContractRef,
}

/// Which of the two written shapes a record is: a reading, or a context set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// A reading (a fold receipt included), written with the profile's `field`s.
    Reading,
    /// A context set, written with the profile's `context_field`s.
    Context,
}

impl OutputRecord {
    /// The record of `envelope` in `read`'s log, written under `contract`. Read every record of
    /// the log in order through the same `read`: a context record becomes the context in force
    /// for the readings after it.
    ///
    /// A sample document sealed by a source `read` names as a sample source gives its own typed
    /// value, time, quality, unit, key and status words: one value rule for every output
    /// (hole 58). A value read before the source described the point is at most uncertain.
    ///
    /// # Errors
    /// The record's site is unknown, its observation does not open, its context does not open,
    /// or its payload does not read back as its encoding.
    pub fn from_envelope(
        envelope: &Envelope,
        contract: ContractRef,
        read: &mut ReadContext,
    ) -> Result<Self, Error> {
        let log = read.log.clone();
        let log = &log;
        let site = envelope
            .site(log)
            .map_err(|_| Error::Wire("the record's site is unknown to this reader"))?
            .to_string();
        let context = envelope
            .open::<Snapshot>()
            .transpose()
            .map_err(|_| Error::Wire("the record's context does not open"))?;
        let message_count = kyubi_observation_contract::message_count(envelope.record())
            .map_err(|_| Error::Wire("the record's fold receipt does not open"))?;
        let position = envelope.id().get();
        read.link(envelope);
        if let Some(snapshot) = &context {
            read.sealed(snapshot, position);
        }
        let mut record = Self {
            shape: context.is_some().then_some(Shape::Context),
            kind: envelope.record().kind().code(),
            site,
            site_name: None,
            log_name: log.to_string(),
            log: log.genesis().to_string(),
            position,
            hash: envelope.hash().to_string(),
            envelope: envelope.clone(),
            source_time_ms: None,
            observed_time_ms: None,
            device: None,
            point: None,
            point_id: None,
            value: None,
            quality: None,
            native_status: None,
            unit: None,
            sample_key: None,
            status: Vec::new(),
            quality_refused: false,
            message_count,
            context,
            index: read.at(position),
            contract,
        };
        let reading = kyubi_observation_contract::latest(envelope.record())
            .map_err(|_| Error::Wire("the record's observation does not open"))?;
        if let Some(v) = reading {
            record.shape = Some(Shape::Reading);
            record.source_time_ms = v.t_origin.map(|t| t.get());
            record.observed_time_ms = Some(v.t_wall.get());
            record.device = Some(v.channel.device.to_string());
            record.point = Some(v.channel.address.to_string());
            record.point_id = Some(v.channel.id().to_string());
            record.quality = v.source_quality.map(|q| q.class.code());
            record.native_status = v.source_quality.and_then(|q| q.native);
            let bytes = v.payload.as_bytes();
            let sample = read.samples.read(&v.channel, bytes);
            match sample {
                Some(sample) => record.sample(sample),
                None => record.value = Some(typed_from_sealed(v.channel.encoding, bytes)?),
            }
        }
        Ok(record)
    }

    fn sample(&mut self, sample: kyubi_adapter_contract::sample_reading::Reading) {
        use kyubi_adapter_contract::sample_reading::Value as V;
        self.source_time_ms = self.source_time_ms.or(sample.time_ms);
        if self.quality.is_none() {
            match sample.quality.map(QualityClass::from_code) {
                Some(Some(class)) => self.quality = Some(class.code()),
                Some(None) => self.quality_refused = true,
                None => {}
            }
        }
        if sample.before_description() {
            let uncertain = QualityClass::Uncertain.code();
            self.quality = Some(self.quality.map_or(uncertain, |q| q.max(uncertain)));
        }
        self.unit.clone_from(&sample.unit);
        self.value = Some(match sample.value {
            V::Scalar(ScalarValue::Signed(x)) => Typed::I64(x),
            V::Scalar(ScalarValue::Unsigned(x)) => Typed::U64(x),
            V::Scalar(ScalarValue::Boolean(x)) => Typed::Bool(x),
            V::Scalar(ScalarValue::Float32(x)) => Typed::F32(x),
            V::Scalar(ScalarValue::Float64(x)) => Typed::F64(x),
            V::Text(x) => Typed::Utf8(x),
            V::Json(x) => Typed::Json(x),
        });
        self.sample_key = Some(sample.key);
        self.status = sample.status;
    }

    /// The same record carrying the site's signed name.
    #[must_use]
    pub fn named(mut self, site_name: Option<&str>) -> Self {
        self.site_name = site_name.map(str::to_owned);
        self
    }

    /// Record kind code.
    pub fn kind(&self) -> u8 {
        self.kind
    }
    /// A reading or a context set; `None` for any other record (refused by every output).
    pub fn shape(&self) -> Option<Shape> {
        self.shape
    }
    /// Position in the log.
    pub fn position(&self) -> u64 {
        self.position
    }
    /// The reading's value, typed; `None` when the record carries none.
    pub fn value(&self) -> Option<&Typed> {
        self.value.as_ref()
    }
    /// Quality class code.
    pub fn quality(&self) -> Option<u8> {
        self.quality
    }
    /// Engineering unit.
    pub fn unit(&self) -> Option<&str> {
        self.unit.as_deref()
    }
    /// Device clock, never replaced by receipt time.
    pub fn source_time_ms(&self) -> Option<i64> {
        self.source_time_ms
    }
    /// The sample document's key, when the reading came from one.
    pub fn sample_key(&self) -> Option<&str> {
        self.sample_key.as_deref()
    }
    /// The source's status words.
    pub fn status(&self) -> &[String] {
        &self.status
    }
    /// Messages a fold receipt stands for (1 for a reading, 0 for other records).
    pub fn message_count(&self) -> u64 {
        self.message_count
    }
    /// The sealed context set, when this record carries one.
    pub fn context(&self) -> Option<&Snapshot> {
        self.context.as_ref()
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
    /// The sealed envelope, under the bytes rule.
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
    /// A sample document's key.
    SampleKey,
    /// The source's status words, comma separated.
    Status,
    /// Messages a fold receipt stands for.
    MessageCount,
    /// A field of the reading's confirmed context: the field's `path` from the profile's
    /// context root (reference attributes, then one attribute).
    Context,
    /// A context record's revision.
    ContextVersion,
    /// A context record's effective time.
    ContextValidFrom,
    /// A context record's whole set, as JSON (under the JSON rule).
    ContextDocument,
    /// How many things a context record holds.
    ContextThings,
    /// Contract name.
    Contract,
    /// Contract version.
    ContractVersion,
}

impl Part {
    /// A part only a context record has.
    fn of_context_record(self) -> bool {
        matches!(
            self,
            Self::ContextVersion
                | Self::ContextValidFrom
                | Self::ContextDocument
                | Self::ContextThings
        )
    }

    /// A part only a reading has.
    fn of_reading(self) -> bool {
        matches!(
            self,
            Self::SourceTime
                | Self::ObservedTime
                | Self::Time
                | Self::Device
                | Self::Point
                | Self::PointId
                | Self::Value
                | Self::ValueKind
                | Self::Quality
                | Self::NativeStatus
                | Self::Unit
                | Self::SampleKey
                | Self::Status
                | Self::MessageCount
                | Self::Context
        )
    }
}

/// How large integers are written in a text format whose readers keep 53-bit numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LargeIntegers {
    /// As numbers, whatever their size.
    Number,
    /// As text beyond ±2^`safe_integer_bits`.
    Text,
}

/// How opaque bytes are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BytesRule {
    /// As the bytes themselves, where the format carries bytes (rows, Sparkplug).
    Raw,
    /// Standard base64 text.
    Base64,
    /// Lower-case hex text.
    Hex,
    /// Not written: the reading is refused and recorded as a loss at signing.
    Refuse,
}

/// How a JSON value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonRule {
    /// As a JSON value in a JSON format (text elsewhere).
    Embed,
    /// As text holding the JSON.
    Text,
}

/// How a non-finite float (NaN, ±infinity) is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NonFinite {
    /// As it is, in a format that carries it (Sparkplug, Parquet, SQL).
    Keep,
    /// As no value, recorded as a loss with the record.
    NoValue,
}

/// The value rules of a write profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueRules {
    /// Large integers (JSON formats only).
    pub large_integers: LargeIntegers,
    /// With `large_integers = "text"`: integers beyond ±2^bits are written as text (53 for
    /// readers that keep IEEE doubles, as JavaScript does).
    pub safe_integer_bits: u32,
    /// Opaque bytes.
    pub bytes: BytesRule,
    /// JSON values.
    pub json: JsonRule,
    /// Non-finite floats.
    pub non_finite: NonFinite,
    /// Row profiles: text holding NUL (U+0000).
    #[serde(default, skip_serializing_if = "TextNul::is_keep")]
    pub text_nul: TextNul,
}

/// How a row profile writes text that holds NUL (U+0000).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextNul {
    /// As it is, where every target's text holds NUL.
    #[default]
    Keep,
    /// As no value, recorded as a loss with the record, where a target's text cannot hold NUL
    /// (PostgreSQL `text` refuses it): the insert never fails on it.
    NoValue,
}

impl TextNul {
    fn is_keep(&self) -> bool {
        *self == Self::Keep
    }
}

/// The declared type of a row column or a typed null.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    /// Boolean.
    Bool,
    /// Signed 8-bit.
    I8,
    /// Signed 16-bit.
    I16,
    /// Signed 32-bit.
    I32,
    /// Signed 64-bit.
    I64,
    /// Unsigned 8-bit.
    U8,
    /// Unsigned 16-bit.
    U16,
    /// Unsigned 32-bit.
    U32,
    /// Unsigned 64-bit.
    U64,
    /// Single-precision float.
    F32,
    /// Double-precision float.
    F64,
    /// Text.
    Text,
    /// Bytes.
    Bytes,
    /// Milliseconds since the Unix epoch.
    TimeMs,
}

/// A field's role in its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// An identifying column (an InfluxDB tag).
    Tag,
    /// A value column (an InfluxDB field).
    Field,
    /// The record's time column.
    Time,
    /// A Sparkplug metric.
    Metric,
    /// A property of the profile's value metric.
    Property,
}

/// One field a profile writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldRule {
    /// The output name (a dotted name nests in JSON).
    pub name: String,
    /// The record part written there.
    pub part: Part,
    /// For `part = "context"`: the path from the context root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Row profiles: the column's declared type.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub column_type: Option<ColumnType>,
    /// Row and Sparkplug profiles: the field's role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Row value columns: the value kinds written to this column (others leave it null).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<String>>,
    /// Row text and bytes columns: the most bytes the target holds in one cell (its own limit,
    /// as data); a longer value is no value and a recorded loss, never cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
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

/// Sparkplug datatype names per value kind (the specification's names; the session maps them to
/// codes), and the Sparkplug language whose quality table the quality property uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SparkplugRules {
    /// Value kind name (`i64`, `text`, ... and `time`) → Sparkplug datatype name.
    pub datatypes: BTreeMap<String, String>,
    /// The datatype name of an Int32 property.
    pub int32: String,
    /// The Sparkplug language (context/languages/<name>.json) whose numeric quality rule gives
    /// the property's name and the code each quality class is sent as: one table, read and write.
    pub quality_language: String,
}

/// Where a reading's context fields resolve from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextRules {
    /// The entity whose things are the readings' channels (their id is the point id).
    pub root: String,
    /// The path from the root whose value is the unit of a reading that carries none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// The tables a row profile writes: one per shape, so a sink never tells them apart by columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowTables {
    /// The table of readings.
    pub readings: String,
    /// The table of context sets (a profile with context fields names it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

/// A write profile: how one output format writes a record. Data, versioned, fingerprinted.
///
/// Fingerprint rule: the digest covers the parsed profile without its `label`; a field added to
/// this type later is an `Option` left out when absent, so existing profiles keep their digest.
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
    /// The content type of an encoded message (family `json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Value rules.
    pub values: ValueRules,
    /// Sparkplug datatypes and quality (family `sparkplug` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sparkplug: Option<SparkplugRules>,
    /// Context resolution, when a field writes a reading's context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextRules>,
    /// The tables of each shape (family `row` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tables: Option<RowTables>,
    /// Row profiles: per target (`postgresql`, `mysql`, ...), the target's own type for every
    /// column type the profile declares, so a sink never picks one that cuts a value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub native: BTreeMap<String, BTreeMap<String, String>>,
    /// A reading's fields, in output order.
    #[serde(rename = "field")]
    pub fields: Vec<FieldRule>,
    /// A context record's fields, in output order; none: context records are refused (a loss).
    #[serde(
        default,
        rename = "context_field",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub context_fields: Vec<FieldRule>,
}

/// Bounds on a write profile and on one encoded record: settings (config/output-formats.toml).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputLimits {
    /// Most fields a profile may declare.
    pub max_fields: usize,
    /// Most nesting levels of a dotted field name.
    pub max_depth: usize,
    /// Most bytes of a profile document.
    pub max_profile_bytes: usize,
    /// Most bytes of one encoded record (message bytes, or the cells' sizes of a row or metrics).
    pub max_record_bytes: usize,
    /// Most bytes of a Sparkplug language document a profile reads its quality table from.
    pub max_language_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputSettings {
    limits: OutputLimits,
}

impl OutputLimits {
    /// The limits of an output-formats settings document.
    ///
    /// # Errors
    /// The document does not read, or a limit is zero.
    pub fn from_settings(document: &str) -> Result<Self, Error> {
        let settings: OutputSettings = toml::from_str(document)
            .map_err(|_| Error::Document("output-format settings do not read"))?;
        let l = settings.limits;
        if [
            l.max_fields,
            l.max_depth,
            l.max_profile_bytes,
            l.max_record_bytes,
            l.max_language_bytes,
        ]
        .contains(&0)
        {
            return Err(Error::Budget("zero output-format limit"));
        }
        Ok(l)
    }
}

/// The one loading path of write profiles: the limits from settings, the folder the Sparkplug
/// languages are read from, the context model context paths are checked against (the selected
/// packs' shapes) and the datatype names the Sparkplug codec writes, both injected by the
/// composition root.
#[derive(Debug, Clone)]
pub struct Formats {
    limits: OutputLimits,
    /// Where Sparkplug languages are read from; `None` for an output that writes no Sparkplug
    /// (its Sparkplug profile does not load).
    languages: Option<PathBuf>,
    model: BTreeMap<String, Definition>,
    /// Sparkplug datatype name → the value kind it carries (`time` for a date-time).
    datatypes: BTreeMap<String, String>,
}

impl Formats {
    /// Profiles loaded under `settings` (an output-formats settings document), reading languages
    /// from `languages` (context/languages); no context model and no Sparkplug datatypes yet.
    ///
    /// # Errors
    /// The settings do not read.
    pub fn new(settings: &str, languages: &Path) -> Result<Self, Error> {
        Ok(Self {
            limits: OutputLimits::from_settings(settings)?,
            languages: Some(languages.to_owned()),
            model: BTreeMap::new(),
            datatypes: BTreeMap::new(),
        })
    }

    /// Profiles loaded under `settings` for an output that writes messages or rows only: no
    /// languages folder is read, so a Sparkplug profile does not load through it.
    ///
    /// # Errors
    /// The settings do not read.
    pub fn without_languages(settings: &str) -> Result<Self, Error> {
        Ok(Self {
            limits: OutputLimits::from_settings(settings)?,
            languages: None,
            model: BTreeMap::new(),
            datatypes: BTreeMap::new(),
        })
    }

    /// The context model (entity → declared attributes and references) context paths are
    /// checked against; with none, a profile that writes context does not load.
    #[must_use]
    pub fn with_context_model(mut self, model: BTreeMap<String, Definition>) -> Self {
        self.model = model;
        self
    }

    /// The datatypes the Sparkplug codec writes a value as, each with the value kind it carries
    /// (`kyubi_sparkplug::DataType::value_kinds`: `("Int16", "i16")`, `("DateTime", "time")`,
    /// ...); a profile's datatype must carry its kind as the profile writes it. With none, a
    /// Sparkplug profile does not load.
    #[must_use]
    pub fn with_sparkplug_datatypes<'a>(
        mut self,
        datatypes: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        self.datatypes = datatypes
            .into_iter()
            .map(|(name, kind)| (name.to_owned(), kind.to_owned()))
            .collect();
        self
    }

    /// The limits in force.
    pub fn limits(&self) -> OutputLimits {
        self.limits
    }

    /// Load and compile a profile document.
    ///
    /// # Errors
    /// Malformed, over its bounds, a field name empty or repeated, a nesting conflict (a name
    /// both a leaf and an object, or one object's fields not listed together), a rule the family
    /// cannot carry, a context path the context model does not hold, a Sparkplug profile without
    /// its datatypes or quality language or naming a datatype the codec does not write, or a
    /// language that cannot be read within its bound.
    pub fn load(&self, profile: &[u8]) -> Result<Compiled, Error> {
        Compiled::load(profile, self)
    }

    fn language(&self, name: &str) -> Result<String, Error> {
        let limit = std::num::NonZeroUsize::new(self.limits.max_language_bytes)
            .ok_or(Error::Budget("zero output-format limit"))?;
        if name.is_empty() || name.contains(['/', '\\', '.']) {
            return Err(Error::Document("a language name is a plain name"));
        }
        let folder = self
            .languages
            .as_ref()
            .ok_or(Error::Document("this output reads no metric languages"))?;
        let bytes = kyubi_fs::read_bounded(&folder.join(format!("{name}.json")), limit)
            .map_err(Error::Pin)?;
        String::from_utf8(bytes).map_err(|_| Error::Document("language is not UTF-8"))
    }

    /// Whether `path` from `root` is reference attributes, then one attribute (or `id`), in the
    /// context model.
    fn holds_path(&self, root: &str, path: &str) -> bool {
        let mut entity = root;
        let mut steps = path.split('.').peekable();
        if steps.peek().is_none_or(|s| s.is_empty()) {
            return false;
        }
        while let Some(step) = steps.next() {
            let Some(definition) = self.model.get(entity) else {
                return false;
            };
            if steps.peek().is_none() {
                return step == "id" || definition.attributes.contains_key(step);
            }
            match definition.references.get(step) {
                Some(target) => entity = target,
                None => return false,
            }
        }
        false
    }
}

/// The quality property of a Sparkplug language: its name and the code each class is sent as,
/// the first code a class is listed with (a reader may know several, all legitimate).
#[derive(Debug, Clone, PartialEq, Eq)]
struct QualityCodes {
    property: String,
    codes: BTreeMap<u8, i32>,
}

impl QualityCodes {
    /// The canonical form the profile's fingerprint covers.
    fn canonical(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec(&self.property).unwrap_or_default();
        for (class, code) in &self.codes {
            out.extend_from_slice(format!(",{class}:{code}").as_bytes());
        }
        out
    }

    fn from_language(text: &str) -> Result<Self, Error> {
        struct Ordered(Vec<(String, u8)>);
        impl<'de> Deserialize<'de> for Ordered {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct Visit;
                impl<'de> serde::de::Visitor<'de> for Visit {
                    type Value = Ordered;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a table of quality codes to classes")
                    }
                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> Result<Ordered, A::Error> {
                        let mut out = Vec::new();
                        while let Some(entry) = map.next_entry::<String, u8>()? {
                            out.push(entry);
                        }
                        Ok(Ordered(out))
                    }
                }
                d.deserialize_map(Visit)
            }
        }
        #[derive(Deserialize)]
        struct Rule {
            property: String,
            table: Ordered,
        }
        #[derive(Deserialize)]
        struct Language {
            #[serde(default)]
            quality: Vec<Rule>,
        }
        let language: Language = serde_json::from_str(text)
            .map_err(|_| Error::Document("Sparkplug language does not read"))?;
        let rule = language
            .quality
            .into_iter()
            .find(|r| r.table.0.iter().all(|(k, _)| k.parse::<i32>().is_ok()))
            .ok_or(Error::Document(
                "the Sparkplug language has no numeric quality rule",
            ))?;
        let mut codes = BTreeMap::new();
        for (code, class) in rule.table.0 {
            let code: i32 = code
                .parse()
                .map_err(|_| Error::Document("a quality code is no Int32"))?;
            codes.entry(class).or_insert(code);
        }
        Ok(Self {
            property: rule.property,
            codes,
        })
    }
}

/// A loaded, checked, compiled write profile. Compiled once per signed contract.
#[derive(Debug, Clone)]
pub struct Compiled {
    profile: WriteProfile,
    digest: String,
    tree: Vec<Node>,
    context_tree: Vec<Node>,
    quality: Option<QualityCodes>,
    limits: OutputLimits,
}

#[derive(Debug, Clone)]
enum Node {
    Leaf(String, FieldRule),
    Object(String, Vec<Node>),
}

fn natural_type(part: Part, rules: &ValueRules) -> Option<ColumnType> {
    use ColumnType as C;
    Some(match part {
        Part::Site
        | Part::SiteName
        | Part::Log
        | Part::LogName
        | Part::Hash
        | Part::Device
        | Part::Point
        | Part::PointId
        | Part::ValueKind
        | Part::Unit
        | Part::SampleKey
        | Part::Status
        | Part::Context
        | Part::ContextVersion
        | Part::ContextDocument
        | Part::Contract => C::Text,
        Part::Position | Part::MessageCount | Part::ContractVersion | Part::ContextThings => C::U64,
        Part::Kind | Part::Quality => C::U8,
        Part::NativeStatus => C::U32,
        Part::SourceTime | Part::ObservedTime | Part::Time | Part::ContextValidFrom => C::TimeMs,
        Part::Evidence => return bytes_type(rules),
        Part::Value => return None,
    })
}

/// The type opaque bytes are written as under `rules`: bytes when raw, text when hex or base64;
/// none when refused.
fn bytes_type(rules: &ValueRules) -> Option<ColumnType> {
    match rules.bytes {
        BytesRule::Raw => Some(ColumnType::Bytes),
        BytesRule::Base64 | BytesRule::Hex => Some(ColumnType::Text),
        BytesRule::Refuse => None,
    }
}

impl Compiled {
    /// Load and compile a profile document through `formats` (only [`Formats::load`] calls it).
    fn load(bytes: &[u8], formats: &Formats) -> Result<Self, Error> {
        if bytes.len() > formats.limits.max_profile_bytes {
            return Err(Error::Budget("write profile bytes"));
        }
        let text =
            std::str::from_utf8(bytes).map_err(|_| Error::Document("profile is not UTF-8"))?;
        let profile: WriteProfile =
            toml::from_str(text).map_err(|_| Error::Document("write profile does not read"))?;
        Self::new(profile, formats)
    }

    fn new(profile: WriteProfile, formats: &Formats) -> Result<Self, Error> {
        let limits = formats.limits;
        let language = |name: &str| formats.language(name);
        if profile.fields.is_empty() {
            return Err(Error::Document("a write profile writes at least one field"));
        }
        if profile.fields.len() + profile.context_fields.len() > limits.max_fields {
            return Err(Error::Budget("write profile fields"));
        }
        let family = profile.family;
        let values = &profile.values;
        if family == Family::Json {
            if values.non_finite == NonFinite::Keep {
                return Err(Error::Document("JSON carries no non-finite numbers"));
            }
            if values.bytes == BytesRule::Raw {
                return Err(Error::Document("JSON carries no raw bytes"));
            }
            if profile.content_type.as_deref().is_none_or(str::is_empty) {
                return Err(Error::Document("a JSON profile names its content type"));
            }
        }
        let quality = match (family, &profile.sparkplug) {
            (Family::Sparkplug, None) => {
                return Err(Error::Document(
                    "a Sparkplug profile names its datatypes and quality language",
                ));
            }
            (Family::Sparkplug, Some(sp)) => {
                let carried = |name: &str| {
                    formats
                        .datatypes
                        .get(name)
                        .map(String::as_str)
                        .ok_or(Error::Document(
                            "a Sparkplug datatype name is not one the codec writes",
                        ))
                };
                for (kind, name) in &sp.datatypes {
                    if carried(name)? != written_kind(kind, values)? {
                        return Err(Error::Document(
                            "a Sparkplug datatype does not carry its kind as the profile writes it",
                        ));
                    }
                }
                if carried(&sp.int32)? != "i32" {
                    return Err(Error::Document(
                        "the quality property's datatype carries no Int32",
                    ));
                }
                let codes = QualityCodes::from_language(&language(&sp.quality_language)?)?;
                if text_bound(&codes.property, limits).is_err() {
                    return Err(Error::Budget("quality property name"));
                }
                Some(codes)
            }
            (_, Some(_)) => {
                return Err(Error::Document(
                    "only a Sparkplug profile has Sparkplug rules",
                ));
            }
            _ => None,
        };
        if let Some(context) = &profile.context {
            let paths = profile
                .fields
                .iter()
                .filter_map(|f| f.path.as_deref())
                .chain(context.unit.as_deref());
            for path in paths {
                if !formats.holds_path(&context.root, path) {
                    return Err(Error::Document(
                        "a context path is not in the context model",
                    ));
                }
            }
        }
        match (family, &profile.tables) {
            (Family::Row, None) => {
                return Err(Error::Document("a row profile names its tables"));
            }
            (Family::Row, Some(t)) => {
                if t.readings.is_empty()
                    || t.context.as_deref() == Some("")
                    || t.context.is_some() == profile.context_fields.is_empty()
                {
                    return Err(Error::Document(
                        "a row profile names its readings table, and a context table when it writes context records",
                    ));
                }
            }
            (_, Some(_)) => return Err(Error::Document("only a row profile names tables")),
            _ => {}
        }
        let check = |f: &FieldRule, reading: bool| -> Result<(), Error> {
            if (reading && f.part.of_context_record()) || (!reading && f.part.of_reading()) {
                return Err(Error::Document(
                    "a reading field writes no context-record part; a context field no reading part",
                ));
            }
            if (f.part == Part::Context) != f.path.is_some() {
                return Err(Error::Document(
                    "a context field, and only one, names a path",
                ));
            }
            if f.part == Part::Context && profile.context.is_none() {
                return Err(Error::Document(
                    "a context field needs the profile's context root",
                ));
            }
            if let Some(max) = f.max_bytes
                && (max == 0
                    || family != Family::Row
                    || !matches!(f.column_type, Some(ColumnType::Text | ColumnType::Bytes)))
            {
                return Err(Error::Document(
                    "only a row text or bytes column names a non-zero max_bytes",
                ));
            }
            match family {
                Family::Json => {
                    if f.column_type.is_some() || f.role.is_some() || f.kinds.is_some() {
                        return Err(Error::Document("a JSON field has no type, role or kinds"));
                    }
                }
                Family::Row => {
                    let declared = f
                        .column_type
                        .ok_or(Error::Document("a row field declares its column type"))?;
                    if matches!(f.role, Some(Role::Metric | Role::Property)) {
                        return Err(Error::Document("a row field is a tag, field or time"));
                    }
                    match (f.part, &f.kinds) {
                        (Part::Value, None) => {
                            return Err(Error::Document("a row value column names its kinds"));
                        }
                        (Part::Value, Some(kinds)) => {
                            for k in kinds {
                                let kind = KIND_NAMES.iter().find(|n| **n == k.as_str()).ok_or(
                                    Error::Document("a row value column names an unknown kind"),
                                )?;
                                if !fits_kind(kind, declared, values) {
                                    return Err(Error::Document(
                                        "a row value column's kind does not fit its type",
                                    ));
                                }
                            }
                        }
                        (_, Some(_)) => {
                            return Err(Error::Document("only a value column names kinds"));
                        }
                        (part, None) => {
                            let natural = natural_type(part, values)
                                .ok_or(Error::Document("a row column's part has no type"))?;
                            if !widens(natural, declared) {
                                return Err(Error::Document(
                                    "a row column's type does not hold its part",
                                ));
                            }
                        }
                    }
                }
                Family::Sparkplug => {
                    if f.column_type.is_some() || f.kinds.is_some() {
                        return Err(Error::Document("a Sparkplug field has no type or kinds"));
                    }
                    if matches!(f.role, Some(Role::Tag | Role::Field | Role::Time)) {
                        return Err(Error::Document(
                            "a Sparkplug field is a metric or a property",
                        ));
                    }
                    if sparkplug_role(f) == Role::Property {
                        if f.part == Part::Value {
                            return Err(Error::Document("the value is a metric, never a property"));
                        }
                        // The specification has no bytes property (kyubi_sparkplug::PropertyValue).
                        if natural_type(f.part, values) == Some(ColumnType::Bytes) {
                            return Err(Error::Document("a Sparkplug property carries no bytes"));
                        }
                    }
                }
            }
            Ok(())
        };
        let tree = build_tree(&profile.fields, family, limits, |f| check(f, true))?;
        let context_tree =
            build_tree(&profile.context_fields, family, limits, |f| check(f, false))?;
        check_native(&profile)?;
        for fields in [&profile.fields, &profile.context_fields] {
            if family == Family::Row
                && fields.iter().filter(|f| f.role == Some(Role::Time)).count() > 1
            {
                return Err(Error::Document("a row has at most one time column"));
            }
            if family == Family::Sparkplug
                && fields.iter().any(|f| sparkplug_role(f) == Role::Property)
                && !fields
                    .iter()
                    .any(|f| f.part == Part::Value && sparkplug_role(f) == Role::Metric)
            {
                return Err(Error::Document(
                    "Sparkplug properties need the value metric they belong to",
                ));
            }
        }
        let mut canonical = profile.clone();
        canonical.label = String::new();
        let mut canonical = serde_json::to_vec(&canonical)
            .map_err(|_| Error::Document("write profile does not serialise"))?;
        // The quality table a Sparkplug profile writes from is part of what it means.
        if let Some(q) = &quality {
            canonical.extend_from_slice(&q.canonical());
        }
        let digest = kyubi_fs::hex::encode(&Sha256::digest(&canonical));
        Ok(Self {
            profile,
            digest,
            tree,
            context_tree,
            quality,
            limits,
        })
    }

    /// The profile.
    pub fn profile(&self) -> &WriteProfile {
        &self.profile
    }

    /// The fingerprint of the profile's canonical form (parsed, without its label: the same on
    /// every platform and through a relabel).
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// `<id>@<version>`, the `kyubi-format` audit value.
    pub fn cite(&self) -> String {
        format!("{}@{}", self.profile.id, self.profile.version)
    }

    /// The fields a record of `shape` is written with, by output name, in profile order: the one
    /// answer to what a message, row or metric list written under this profile holds. Every
    /// output's describe answers from it, so no package keeps its own copy of its body's fields.
    pub fn emitted(&self, shape: Shape) -> impl Iterator<Item = &str> {
        match shape {
            Shape::Reading => &self.profile.fields,
            Shape::Context => &self.profile.context_fields,
        }
        .iter()
        .map(|f| f.name.as_str())
    }

    /// The type `target` declares a column of type `column` with (`[native.<target>]`), as the
    /// profile names it; `None` for a target the profile does not write.
    pub fn native(&self, target: &str, column: ColumnType) -> Option<&str> {
        self.profile
            .native
            .get(target)?
            .iter()
            .find(|(name, _)| column_type_named(name) == Some(column))
            .map(|(_, native)| native.as_str())
    }
}

/// The column type a profile names `name`.
fn column_type_named(name: &str) -> Option<ColumnType> {
    use serde::de::IntoDeserializer;
    let name: serde::de::value::StrDeserializer<'_, serde::de::value::Error> =
        name.into_deserializer();
    ColumnType::deserialize(name).ok()
}

/// A row profile names, per target, a native type for every column type it declares (and only
/// for column types); no other family names native types.
fn check_native(profile: &WriteProfile) -> Result<(), Error> {
    if profile.family != Family::Row {
        return if profile.native.is_empty() {
            Ok(())
        } else {
            Err(Error::Document(
                "only a row profile names native column types",
            ))
        };
    }
    if profile.native.is_empty() {
        return Err(Error::Document(
            "a row profile names each target's native column types",
        ));
    }
    let declared: Vec<ColumnType> = profile
        .fields
        .iter()
        .chain(&profile.context_fields)
        .filter_map(|f| f.column_type)
        .collect();
    for types in profile.native.values() {
        let mut named = Vec::with_capacity(types.len());
        for (name, native) in types {
            let column = column_type_named(name)
                .ok_or(Error::Document("a native type is named for no column type"))?;
            if native.is_empty() {
                return Err(Error::Document("a native type name is empty"));
            }
            named.push(column);
        }
        if !declared.iter().all(|t| named.contains(t)) {
            return Err(Error::Document(
                "a target names no native type for a column type the profile declares",
            ));
        }
    }
    Ok(())
}

fn text_bound(text: &str, limits: OutputLimits) -> Result<(), Error> {
    if text.len() > limits.max_record_bytes {
        Err(Error::Budget("text bound"))
    } else {
        Ok(())
    }
}

fn build_tree(
    fields: &[FieldRule],
    family: Family,
    limits: OutputLimits,
    check: impl Fn(&FieldRule) -> Result<(), Error>,
) -> Result<Vec<Node>, Error> {
    let mut tree = Vec::new();
    for field in fields {
        check(field)?;
        let path: Vec<&str> = if family == Family::Json {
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
        insert(&mut tree, &path, field)?;
    }
    Ok(tree)
}

fn insert(nodes: &mut Vec<Node>, path: &[&str], field: &FieldRule) -> Result<(), Error> {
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
        nodes.push(Node::Leaf((*head).to_owned(), field.clone()));
        return Ok(());
    }
    match at {
        // Output order is the profile's: an object's fields are listed together.
        Some(i) if i + 1 != nodes.len() => Err(Error::Collision(format!(
            "the fields of {head} are not listed together"
        ))),
        Some(i) => match &mut nodes[i] {
            Node::Object(_, children) => insert(children, rest, field),
            Node::Leaf(..) => Err(Error::Collision(format!(
                "field {head} is both a value and an object"
            ))),
        },
        None => {
            let mut children = Vec::new();
            insert(&mut children, rest, field)?;
            nodes.push(Node::Object((*head).to_owned(), children));
            Ok(())
        }
    }
}

/// Value kind names, as profiles and losses name them.
const KIND_NAMES: [&str; 14] = [
    "bool", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64", "text", "json",
    "bytes",
];

/// The kind a Sparkplug profile's datatype key (a value kind, or `time`) is written as: JSON as
/// text, bytes as bytes when raw and as text under hex or base64. Refused bytes and an unknown key
/// name no datatype.
fn written_kind(key: &str, rules: &ValueRules) -> Result<&'static str, Error> {
    match key {
        "time" => Ok("time"),
        "json" => Ok("text"),
        "bytes" => match rules.bytes {
            BytesRule::Raw => Ok("bytes"),
            BytesRule::Base64 | BytesRule::Hex => Ok("text"),
            BytesRule::Refuse => Err(Error::Document("refused bytes name no Sparkplug datatype")),
        },
        key => KIND_NAMES
            .iter()
            .copied()
            .find(|k| *k == key)
            .ok_or(Error::Document(
                "a Sparkplug datatype key is not a value kind or time",
            )),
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

fn kind_type(kind: &str) -> ColumnType {
    use ColumnType as C;
    match kind {
        "bool" => C::Bool,
        "i8" => C::I8,
        "u8" => C::U8,
        "i16" => C::I16,
        "u16" => C::U16,
        "i32" => C::I32,
        "u32" => C::U32,
        "i64" => C::I64,
        "u64" => C::U64,
        "f32" => C::F32,
        "f64" => C::F64,
        "bytes" => C::Bytes,
        _ => C::Text,
    }
}

fn fits_kind(kind: &str, declared: ColumnType, rules: &ValueRules) -> bool {
    if kind == "bytes" {
        // Bytes are written as bytes (raw) or as text (hex, base64): the column says which.
        return bytes_type(rules) == Some(declared);
    }
    widens(kind_type(kind), declared)
}

/// A Sparkplug field's role: as declared, else the value is a metric and the rest properties.
fn sparkplug_role(f: &FieldRule) -> Role {
    f.role.unwrap_or(if f.part == Part::Value {
        Role::Metric
    } else {
        Role::Property
    })
}

/// Whether a value of type `from` is written exactly in a column of type `to`.
fn widens(from: ColumnType, to: ColumnType) -> bool {
    use ColumnType as C;
    let rank_signed = |t| match t {
        C::I8 => Some(1),
        C::I16 => Some(2),
        C::I32 => Some(3),
        C::I64 => Some(4),
        _ => None,
    };
    let rank_unsigned = |t| match t {
        C::U8 => Some(1),
        C::U16 => Some(2),
        C::U32 => Some(3),
        C::U64 => Some(4),
        _ => None,
    };
    from == to
        || matches!((from, to), (C::F32, C::F64) | (C::I64, C::TimeMs) | (C::TimeMs, C::I64))
        || matches!((rank_signed(from), rank_signed(to)), (Some(a), Some(b)) if a <= b)
        || matches!((rank_unsigned(from), rank_unsigned(to)), (Some(a), Some(b)) if a <= b)
        // An unsigned value fits a strictly wider signed column.
        || matches!((rank_unsigned(from), rank_signed(to)), (Some(a), Some(b)) if a < b)
}

/// The audit set every transport carries where it has headers, properties, columns or metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audit {
    log: String,
    position: u64,
    hash: String,
    format: String,
    contract: String,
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
    /// The profile refuses this value or record kind (a recorded loss at signing).
    #[error("this format does not carry {0} values")]
    Kind(&'static str),
    /// The profile is not of the form asked for.
    #[error("this profile writes {0:?}, not the form asked for")]
    Family(Family),
    /// The encoded record is over its bound.
    #[error("one record is {0} bytes, over the bound of {1}")]
    TooLarge(usize, usize),
    /// An addressing part has no value in this record.
    #[error("the record has no {0} to address it by")]
    Address(&'static str),
    /// An addressing value the transport's syntax cannot represent.
    #[error("the transport cannot address by {0}")]
    Escape(&'static str),
}

/// A part of a record written as no value (a non-finite float, a quality the format has no code
/// for): recorded beside the record so the output reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loss {
    /// The output field.
    pub field: String,
    /// Why.
    pub reason: &'static str,
}

/// One part an address is built from: transport addressing data. A part of the record, or one
/// of the transport's own settings (a configured topic), bound once when the output opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AddressPart {
    /// A part of the record.
    Record {
        /// The record part.
        part: Part,
        /// For `part = "context"`: the path from the profile's context root.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// One of the transport's settings, by name ([`Addressing::bind`] gives its value).
    Setting {
        /// The setting's name.
        setting: String,
    },
    /// A setting's value, bound and written under the escape rule (only [`Addressing::bind`]
    /// makes one; never read from data).
    #[serde(skip)]
    Bound(String),
}

impl AddressPart {
    /// A part of the record, with no context path.
    #[must_use]
    pub fn record(part: Part) -> Self {
        Self::Record { part, path: None }
    }
}

/// How a message transport addresses a record (its key and its topic or path parts): the
/// transport's own data; the CLR computes the values, so the transport never reads the record.
/// Checked when it loads: a Kafka topic is exactly one part (Kafka has one name per topic and
/// no way to join parts), so none or more than one is refused there, not at the first record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "AddressingData")]
pub struct Addressing {
    /// The message key (Kafka key, ordering key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<AddressPart>,
    /// The topic or path parts, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topic: Vec<AddressPart>,
    /// How each topic or path part is written in this transport's syntax.
    pub escape: Escape,
}

/// [`Addressing`] as written, before it is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddressingData {
    #[serde(default)]
    key: Option<AddressPart>,
    #[serde(default)]
    topic: Vec<AddressPart>,
    escape: Escape,
}

impl TryFrom<AddressingData> for Addressing {
    type Error = String;
    fn try_from(d: AddressingData) -> Result<Self, String> {
        let addressing = Self {
            key: d.key,
            topic: d.topic,
            escape: d.escape,
        };
        addressing.check().map_err(|e| e.to_string())?;
        Ok(addressing)
    }
}

impl Addressing {
    /// The shape rules of an addressing (also applied to one built in code, when it encodes).
    fn check(&self) -> Result<(), Refused> {
        if matches!(self.escape, Escape::KafkaTopic { .. }) && self.topic.len() != 1 {
            return Err(Refused::Escape(
                "a Kafka topic is exactly one part, neither none nor more than one",
            ));
        }
        Ok(())
    }

    /// The addressing with each setting part bound to its value from `settings`, written under
    /// the escape rule (a topic part) once, here: a value the rule cannot represent is refused
    /// when the output opens, never at its first record.
    ///
    /// # Errors
    /// A setting has no value ([`Refused::Address`]), or the rule refuses it.
    pub fn bind(&self, settings: impl Fn(&str) -> Option<String>) -> Result<Self, Refused> {
        let bind = |part: &AddressPart, escaped: bool| match part {
            AddressPart::Setting { setting } => {
                let value = settings(setting).ok_or(Refused::Address("setting"))?;
                Ok(AddressPart::Bound(if escaped {
                    self.escape.apply(&value)?
                } else {
                    value
                }))
            }
            other => Ok(other.clone()),
        };
        Ok(Self {
            key: self.key.as_ref().map(|k| bind(k, false)).transpose()?,
            topic: self
                .topic
                .iter()
                .map(|t| bind(t, true))
                .collect::<Result<_, _>>()?,
            escape: self.escape,
        })
    }
}

/// How a transport writes one topic or path part so it stays one part: the transport's own
/// rule, named by its addressing data; the CLR holds the functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case", deny_unknown_fields)]
pub enum Escape {
    /// One MQTT topic level ([`mqtt_topic_level`]): the rule MQTT outputs have always used, so
    /// no existing topic or subscription changes.
    MqttTopic,
    /// One REST path segment ([`rest_path_segment`], RFC 3986 section 3.3).
    RestPath,
    /// A Kafka topic name ([`kafka_topic_name`]): Kafka has no escape, so what it cannot
    /// represent is refused. A Kafka topic is one name, so its addressing names exactly one
    /// topic part; parts are never joined, and more than one is refused.
    KafkaTopic {
        /// The longest topic name the cluster takes, 1 to Kafka's own limit of 249 (checked
        /// when the addressing loads).
        #[serde(deserialize_with = "kafka_topic_bound")]
        max_bytes: usize,
    },
}

/// Kafka's own limit on a topic name's length.
const KAFKA_TOPIC_MAX_BYTES: usize = 249;

fn kafka_topic_bound<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    let bound = usize::deserialize(d)?;
    if (1..=KAFKA_TOPIC_MAX_BYTES).contains(&bound) {
        Ok(bound)
    } else {
        Err(serde::de::Error::custom(format!(
            "a Kafka topic bound is 1 to {KAFKA_TOPIC_MAX_BYTES} bytes"
        )))
    }
}

impl Escape {
    /// `value` as one part under this rule.
    ///
    /// # Errors
    /// The rule cannot represent `value` ([`Refused::Escape`]).
    pub fn apply(self, value: &str) -> Result<String, Refused> {
        match self {
            Self::MqttTopic => Ok(mqtt_topic_level(value)),
            Self::RestPath => rest_path_segment(value),
            Self::KafkaTopic { max_bytes } => kafka_topic_name(value, max_bytes),
        }
    }
}

/// Every byte outside RFC 3986's unreserved set (`A-Z a-z 0-9 - _ . ~`) as `%` and two
/// upper-case hex digits.
fn percent_unreserved(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// One MQTT topic level, reversibly: every byte outside the unreserved set percent-encoded, so
/// no `/`, `+`, `#`, NUL or space survives (`tank/level` is `tank%2Flevel`). Never refuses: an
/// empty level is legal MQTT.
pub fn mqtt_topic_level(value: &str) -> String {
    percent_unreserved(value)
}

/// One REST path segment: every byte outside the unreserved set percent-encoded (so `/`, `?`,
/// `#`, `;` and `=` never reach the router), and the segments a path cannot hold refused.
///
/// # Errors
/// The value is empty, `.` or `..` (a dot-segment the server would resolve away).
pub fn rest_path_segment(value: &str) -> Result<String, Refused> {
    if matches!(value, "" | "." | "..") {
        return Err(Refused::Escape("an empty, `.` or `..` path segment"));
    }
    Ok(percent_unreserved(value))
}

/// A Kafka topic name as it is: only `A-Z a-z 0-9 . _ -` (Kafka's legal set), at most
/// `max_bytes` bytes and never over Kafka's own 249.
///
/// # Errors
/// The value is empty, `.` or `..`, longer than `max_bytes`, or holds a character Kafka's
/// topic names cannot (Kafka has no escape).
pub fn kafka_topic_name(value: &str, max_bytes: usize) -> Result<String, Refused> {
    if matches!(value, "" | "." | "..") {
        return Err(Refused::Escape("an empty, `.` or `..` Kafka topic name"));
    }
    if value.len() > max_bytes.min(KAFKA_TOPIC_MAX_BYTES) {
        return Err(Refused::Escape("a Kafka topic name over its bound"));
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(Refused::Escape(
            "a character a Kafka topic name cannot hold",
        ));
    }
    Ok(value.to_owned())
}

/// Bytes, addressing values and the audit set: only [`encode_message`] builds one.
#[derive(Debug, Clone)]
pub struct EncodedMessage {
    bytes: Vec<u8>,
    key: Option<String>,
    topic: Vec<String>,
    content_type: String,
    audit: Audit,
    losses: Vec<Loss>,
}

impl EncodedMessage {
    /// The encoded record.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// The message key, when the transport's addressing names one.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }
    /// The topic or path parts, in order.
    pub fn topic(&self) -> &[String] {
        &self.topic
    }
    /// The content type.
    pub fn content_type(&self) -> &str {
        &self.content_type
    }
    /// The audit set to carry beside it.
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
    /// What of the record was written as no value, and why.
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }
}

/// A typed cell of a [`TypedRow`] or a metric's value.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// No value, of a declared type.
    Null(ColumnType),
    /// Boolean.
    Bool(bool),
    /// Signed 8-bit.
    I8(i8),
    /// Signed 16-bit.
    I16(i16),
    /// Signed 32-bit.
    I32(i32),
    /// Signed 64-bit.
    I64(i64),
    /// Unsigned 8-bit.
    U8(u8),
    /// Unsigned 16-bit.
    U16(u16),
    /// Unsigned 32-bit.
    U32(u32),
    /// Unsigned 64-bit, exact through u64::MAX.
    U64(u64),
    /// Single-precision float.
    F32(f32),
    /// Double-precision float.
    F64(f64),
    /// Text.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// Milliseconds since the Unix epoch.
    TimeMs(i64),
}

impl Cell {
    fn size(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Bytes(b) => b.len(),
            _ => 8,
        }
    }

    fn type_of(&self) -> ColumnType {
        use ColumnType as C;
        match self {
            Self::Null(t) => *t,
            Self::Bool(_) => C::Bool,
            Self::I8(_) => C::I8,
            Self::I16(_) => C::I16,
            Self::I32(_) => C::I32,
            Self::I64(_) => C::I64,
            Self::U8(_) => C::U8,
            Self::U16(_) => C::U16,
            Self::U32(_) => C::U32,
            Self::U64(_) => C::U64,
            Self::F32(_) => C::F32,
            Self::F64(_) => C::F64,
            Self::Text(_) => C::Text,
            Self::Bytes(_) => C::Bytes,
            Self::TimeMs(_) => C::TimeMs,
        }
    }

    /// The cell as plain text (addressing values).
    fn text(&self) -> Option<String> {
        Some(match self {
            Self::Null(_) => return None,
            Self::Bool(x) => x.to_string(),
            Self::I8(x) => x.to_string(),
            Self::I16(x) => x.to_string(),
            Self::I32(x) => x.to_string(),
            Self::I64(x) | Self::TimeMs(x) => x.to_string(),
            Self::U8(x) => x.to_string(),
            Self::U16(x) => x.to_string(),
            Self::U32(x) => x.to_string(),
            Self::U64(x) => x.to_string(),
            Self::F32(x) => format!("{x:?}"),
            Self::F64(x) => format!("{x:?}"),
            Self::Text(s) => s.clone(),
            Self::Bytes(b) => kyubi_fs::hex::encode(b),
        })
    }

    /// The cell widened exactly to `to`; `None` when it does not fit.
    fn widen(self, to: ColumnType) -> Option<Self> {
        use ColumnType as C;
        if self.type_of() == to {
            return Some(self);
        }
        let signed = |x: i64| -> Option<Self> {
            Some(match to {
                C::I8 => Self::I8(i8::try_from(x).ok()?),
                C::I16 => Self::I16(i16::try_from(x).ok()?),
                C::I32 => Self::I32(i32::try_from(x).ok()?),
                C::I64 => Self::I64(x),
                C::TimeMs => Self::TimeMs(x),
                _ => return None,
            })
        };
        let unsigned = |x: u64| -> Option<Self> {
            Some(match to {
                C::U8 => Self::U8(u8::try_from(x).ok()?),
                C::U16 => Self::U16(u16::try_from(x).ok()?),
                C::U32 => Self::U32(u32::try_from(x).ok()?),
                C::U64 => Self::U64(x),
                C::I16 => Self::I16(i16::try_from(x).ok()?),
                C::I32 => Self::I32(i32::try_from(x).ok()?),
                C::I64 => Self::I64(i64::try_from(x).ok()?),
                _ => return None,
            })
        };
        match self {
            Self::Null(_) => Some(Self::Null(to)),
            Self::I8(x) => signed(i64::from(x)),
            Self::I16(x) => signed(i64::from(x)),
            Self::I32(x) => signed(i64::from(x)),
            Self::I64(x) | Self::TimeMs(x) => signed(x),
            Self::U8(x) => unsigned(u64::from(x)),
            Self::U16(x) => unsigned(u64::from(x)),
            Self::U32(x) => unsigned(u64::from(x)),
            Self::U64(x) => unsigned(x),
            Self::F32(x) if to == C::F64 => Some(Self::F64(f64::from(x))),
            _ => None,
        }
    }
}

/// One cell of a [`TypedRow`]: its column name, declared type, role and value.
#[derive(Debug, Clone, PartialEq)]
pub struct RowCell {
    name: String,
    column_type: ColumnType,
    role: Role,
    cell: Cell,
}

impl RowCell {
    /// The column name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The column's declared type (fixed by the profile, the same for every record).
    pub fn column_type(&self) -> ColumnType {
        self.column_type
    }
    /// The column's role.
    pub fn role(&self) -> Role {
        self.role
    }
    /// The value.
    pub fn cell(&self) -> &Cell {
        &self.cell
    }
}

/// Named typed cells plus the audit set: only [`encode_row`] builds one.
#[derive(Debug, Clone)]
pub struct TypedRow {
    shape: Shape,
    table: String,
    cells: Vec<RowCell>,
    audit: Audit,
    losses: Vec<Loss>,
}

impl TypedRow {
    /// Which shape the row is (a reading or a context set): a sink never tells by its columns.
    pub fn shape(&self) -> Shape {
        self.shape
    }
    /// The profile's table for that shape (`[tables]`).
    pub fn table(&self) -> &str {
        &self.table
    }
    /// The cells, in profile order.
    pub fn cells(&self) -> &[RowCell] {
        &self.cells
    }
    /// The audit set (written as columns or metadata by the target).
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
    /// What of the record was written as no value, and why.
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }
}

/// A property of a Sparkplug metric: name, datatype name, value.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    name: String,
    datatype: String,
    value: Cell,
}

impl Property {
    /// The property's name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Its Sparkplug datatype name.
    pub fn datatype(&self) -> &str {
        &self.datatype
    }
    /// Its value.
    pub fn value(&self) -> &Cell {
        &self.value
    }
}

/// One Sparkplug metric: name, datatype name, typed value, source time, alias and properties.
#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    name: String,
    datatype: Option<String>,
    value: Cell,
    timestamp_ms: Option<i64>,
    alias: Option<u64>,
    is_null: bool,
    properties: Vec<Property>,
}

impl Metric {
    /// Metric name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Sparkplug datatype name (the session maps it to its code). `None` only for a value metric
    /// whose record carries no value: it goes out null (`is_null`) under the datatype its birth
    /// announced, which only the session knows; never as a guessed type.
    pub fn datatype(&self) -> Option<&str> {
        self.datatype.as_deref()
    }
    /// The value (a typed null when the metric is null).
    pub fn value(&self) -> &Cell {
        &self.value
    }
    /// The reading's source time.
    pub fn timestamp_ms(&self) -> Option<i64> {
        self.timestamp_ms
    }
    /// The alias the session gave this metric in its birth.
    pub fn alias(&self) -> Option<u64> {
        self.alias
    }
    /// Whether the metric carries no value.
    pub fn is_null(&self) -> bool {
        self.is_null
    }
    /// Properties.
    pub fn properties(&self) -> &[Property] {
        &self.properties
    }
}

/// Sparkplug metrics plus the audit set: only [`encode_metrics`] builds one.
#[derive(Debug, Clone)]
pub struct MetricList {
    metrics: Vec<Metric>,
    audit: Audit,
    losses: Vec<Loss>,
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
    /// What of the record was written as no value, and why.
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }
    /// The same metrics carrying the aliases the Sparkplug session announced in its birth (the
    /// session owns aliases; it changes nothing else).
    #[must_use]
    pub fn aliased(mut self, alias: impl Fn(&str) -> Option<u64>) -> Self {
        for m in &mut self.metrics {
            m.alias = alias(&m.name);
        }
        self
    }
}

fn bytes_cell(rule: BytesRule, bytes: &[u8]) -> Result<Cell, Refused> {
    match rule {
        BytesRule::Raw => Ok(Cell::Bytes(bytes.to_vec())),
        BytesRule::Base64 => Ok(Cell::Text(base64(bytes))),
        BytesRule::Hex => Ok(Cell::Text(kyubi_fs::hex::encode(bytes))),
        BytesRule::Refuse => Err(Refused::Kind("bytes")),
    }
}

/// Collects what is written as no value while one record is encoded.
struct Losses<'a> {
    field: &'a str,
    out: &'a mut Vec<Loss>,
}

impl Losses<'_> {
    fn add(&mut self, reason: &'static str) {
        self.out.push(Loss {
            field: self.field.to_owned(),
            reason,
        });
    }
}

/// A value as a cell of its own kind, under the profile's rules.
fn value_cell(value: &Typed, rules: &ValueRules, losses: &mut Losses<'_>) -> Result<Cell, Refused> {
    let non_finite = |c: Cell, t: ColumnType, losses: &mut Losses<'_>| match rules.non_finite {
        NonFinite::Keep => c,
        NonFinite::NoValue => {
            losses.add("a non-finite number written as no value");
            Cell::Null(t)
        }
    };
    Ok(match value {
        Typed::Bool(x) => Cell::Bool(*x),
        Typed::I8(x) => Cell::I8(*x),
        Typed::I16(x) => Cell::I16(*x),
        Typed::I32(x) => Cell::I32(*x),
        Typed::I64(x) => Cell::I64(*x),
        Typed::U8(x) => Cell::U8(*x),
        Typed::U16(x) => Cell::U16(*x),
        Typed::U32(x) => Cell::U32(*x),
        Typed::U64(x) => Cell::U64(*x),
        Typed::F32(x) if x.is_finite() => Cell::F32(*x),
        Typed::F64(x) if x.is_finite() => Cell::F64(*x),
        Typed::F32(x) => non_finite(Cell::F32(*x), ColumnType::F32, losses),
        Typed::F64(x) => non_finite(Cell::F64(*x), ColumnType::F64, losses),
        Typed::Utf8(x) | Typed::Json(x) => Cell::Text(x.clone()),
        Typed::Bytes(x) => bytes_cell(rules.bytes, x)?,
    })
}

/// The value at `path` of the reading's context in force, or why there is none.
fn resolve(record: &OutputRecord, profile: &Compiled, path: &str) -> Result<String, &'static str> {
    let root = &profile
        .profile
        .context
        .as_ref()
        .ok_or("the profile names no context root")?
        .root;
    let point = record.point_id.as_ref().ok_or("the record has no point")?;
    record
        .index
        .as_ref()
        .map_err(|r| *r)?
        .resolve(root, point, path)
}

/// A context field's value; one that does not resolve is no value, recorded as a loss with why.
fn context_value(
    record: &OutputRecord,
    profile: &Compiled,
    path: Option<&str>,
    losses: &mut Losses<'_>,
) -> Cell {
    match resolve(record, profile, path.unwrap_or_default()) {
        Ok(v) => Cell::Text(v),
        Err(reason) => {
            losses.add(reason);
            Cell::Null(ColumnType::Text)
        }
    }
}

/// One part of the record as a cell of its natural type.
fn part_cell(
    record: &OutputRecord,
    field: &FieldRule,
    profile: &Compiled,
    losses: &mut Losses<'_>,
) -> Result<Cell, Refused> {
    use ColumnType as C;
    let rules = &profile.profile.values;
    let text = |v: &Option<String>| v.clone().map_or(Cell::Null(C::Text), Cell::Text);
    let time = |v: Option<i64>| v.map_or(Cell::Null(C::TimeMs), Cell::TimeMs);
    let snapshot = record.context.as_ref();
    Ok(match field.part {
        Part::Site => Cell::Text(record.site.clone()),
        Part::SiteName => text(&record.site_name),
        Part::Log => Cell::Text(record.log.clone()),
        Part::LogName => Cell::Text(record.log_name.clone()),
        Part::Position => Cell::U64(record.position),
        Part::Hash => Cell::Text(record.hash.clone()),
        // Built only when a profile writes it.
        Part::Evidence => bytes_cell(rules.bytes, &record.envelope.to_bytes())?,
        Part::Kind => Cell::U8(record.kind),
        Part::SourceTime => time(record.source_time_ms),
        Part::ObservedTime => time(record.observed_time_ms),
        Part::Time => time(record.source_time_ms.or(record.observed_time_ms)),
        Part::Device => text(&record.device),
        Part::Point => text(&record.point),
        Part::PointId => text(&record.point_id),
        Part::Value => match &record.value {
            None => Cell::Null(C::Text),
            Some(v) => value_cell(v, rules, losses)?,
        },
        Part::ValueKind => record
            .value
            .as_ref()
            .map_or(Cell::Null(C::Text), |v| Cell::Text(kind_name(v).to_owned())),
        Part::Quality => {
            if record.quality_refused {
                losses.add("the source's quality is no quality class");
            }
            record.quality.map_or(Cell::Null(C::U8), Cell::U8)
        }
        Part::NativeStatus => record.native_status.map_or(Cell::Null(C::U32), Cell::U32),
        // The reading's own unit, else its point's unit in the context in force; one the context
        // does not give is no value and a recorded loss, as every context part.
        Part::Unit => match (
            &record.unit,
            profile
                .profile
                .context
                .as_ref()
                .and_then(|c| c.unit.as_deref()),
        ) {
            (Some(unit), _) => Cell::Text(unit.clone()),
            (None, Some(path)) => context_value(record, profile, Some(path), losses),
            (None, None) => Cell::Null(C::Text),
        },
        Part::SampleKey => text(&record.sample_key),
        Part::Status => {
            if record.status.is_empty() {
                Cell::Null(C::Text)
            } else {
                Cell::Text(record.status.join(","))
            }
        }
        Part::MessageCount => Cell::U64(record.message_count),
        Part::Context => context_value(record, profile, field.path.as_deref(), losses),
        Part::ContextVersion => {
            snapshot.map_or(Cell::Null(C::Text), |s| Cell::Text(s.version.clone()))
        }
        Part::ContextValidFrom => {
            snapshot.map_or(Cell::Null(C::TimeMs), |s| Cell::TimeMs(s.valid_from))
        }
        Part::ContextDocument => match snapshot {
            None => Cell::Null(C::Text),
            Some(s) => Cell::Text(serde_json::to_string(s).map_err(|_| Refused::Kind("context"))?),
        },
        Part::ContextThings => snapshot.map_or(Cell::Null(C::U64), |s| {
            Cell::U64(u64::try_from(s.things.len()).unwrap_or(u64::MAX))
        }),
        Part::Contract => Cell::Text(record.contract.name.clone()),
        Part::ContractVersion => Cell::U64(record.contract.version),
    })
}

/// The shape and fields a record is written with: a reading's, or a context record's (a profile
/// without context fields refuses it); any other record is refused, never written as nulls.
fn fields_of<'a>(
    record: &OutputRecord,
    profile: &'a Compiled,
) -> Result<(Shape, &'a [Node], &'a [FieldRule]), Refused> {
    match record.shape {
        None => Err(Refused::Kind("record")),
        Some(Shape::Context) if profile.profile.context_fields.is_empty() => {
            Err(Refused::Kind("context"))
        }
        Some(Shape::Context) => Ok((
            Shape::Context,
            &profile.context_tree,
            &profile.profile.context_fields,
        )),
        Some(Shape::Reading) => Ok((Shape::Reading, &profile.tree, &profile.profile.fields)),
    }
}

/// The largest integer written as a number under `large_integers = "text"`.
fn safe(rules: &ValueRules) -> u64 {
    1u64.checked_shl(rules.safe_integer_bits)
        .unwrap_or(u64::MAX)
}

fn write_json_text(out: &mut Vec<u8>, s: &str) {
    // serde_json escapes exactly (quotes, backslashes, control characters); writing a &str to a
    // Vec never fails.
    let _ = serde_json::to_writer(&mut *out, s);
}

fn write_signed(out: &mut Vec<u8>, x: i64, rules: &ValueRules) {
    if rules.large_integers == LargeIntegers::Text && x.unsigned_abs() > safe(rules) {
        write_json_text(out, &x.to_string());
    } else {
        out.extend_from_slice(x.to_string().as_bytes());
    }
}

fn write_unsigned(out: &mut Vec<u8>, x: u64, rules: &ValueRules) {
    if rules.large_integers == LargeIntegers::Text && x > safe(rules) {
        write_json_text(out, &x.to_string());
    } else {
        out.extend_from_slice(x.to_string().as_bytes());
    }
}

fn write_json_cell(out: &mut Vec<u8>, cell: &Cell, rules: &ValueRules) {
    match cell {
        Cell::Null(_) => out.extend_from_slice(b"null"),
        Cell::Bool(true) => out.extend_from_slice(b"true"),
        Cell::Bool(false) => out.extend_from_slice(b"false"),
        Cell::I8(x) => write_signed(out, i64::from(*x), rules),
        Cell::I16(x) => write_signed(out, i64::from(*x), rules),
        Cell::I32(x) => write_signed(out, i64::from(*x), rules),
        Cell::I64(x) | Cell::TimeMs(x) => write_signed(out, *x, rules),
        Cell::U8(x) => write_unsigned(out, u64::from(*x), rules),
        Cell::U16(x) => write_unsigned(out, u64::from(*x), rules),
        Cell::U32(x) => write_unsigned(out, u64::from(*x), rules),
        Cell::U64(x) => write_unsigned(out, *x, rules),
        // Each float in its own shortest form; a JSON profile never keeps a non-finite one.
        Cell::F32(x) => out.extend_from_slice(format!("{x:?}").as_bytes()),
        Cell::F64(x) => out.extend_from_slice(format!("{x:?}").as_bytes()),
        Cell::Text(s) => write_json_text(out, s),
        // A JSON profile never writes raw bytes (refused at load).
        Cell::Bytes(b) => write_json_text(out, &base64(b)),
    }
}

/// A sealed JSON document embedded as JSON, exactly as sealed (key order, repeated keys and
/// every digit kept); under `large_integers = "text"` its integers beyond the safe bound are
/// written as text, as every other integer is. The document is checked by the JSON parser
/// (bounded nesting) and then copied in one flat pass: no value tree is built.
fn embedded_json(doc: &str, rules: &ValueRules) -> Option<Vec<u8>> {
    let raw = serde_json::from_str::<&serde_json::value::RawValue>(doc)
        .ok()?
        .get()
        .as_bytes();
    if rules.large_integers == LargeIntegers::Number {
        return Some(raw.to_vec());
    }
    let beyond = |token: &[u8]| {
        let digits = token.strip_prefix(b"-").unwrap_or(token);
        std::str::from_utf8(digits)
            .ok()
            .and_then(|d| d.parse::<u64>().ok())
            .is_none_or(|x| x > safe(rules))
    };
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while let Some(&b) = raw.get(i) {
        let start = i;
        if b == b'"' {
            i += 1;
            while let Some(&c) = raw.get(i) {
                i += if c == b'\\' { 2 } else { 1 };
                if c == b'"' {
                    break;
                }
            }
            out.extend_from_slice(&raw[start..i.min(raw.len())]);
        } else if b == b'-' || b.is_ascii_digit() {
            while raw
                .get(i)
                .is_some_and(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
            {
                i += 1;
            }
            let token = &raw[start..i];
            let integer = !token.iter().any(|c| matches!(c, b'.' | b'e' | b'E'));
            if integer && beyond(token) {
                out.push(b'"');
                out.extend_from_slice(token);
                out.push(b'"');
            } else {
                out.extend_from_slice(token);
            }
        } else {
            out.push(b);
            i += 1;
        }
    }
    Some(out)
}

fn write_nodes(
    out: &mut Vec<u8>,
    nodes: &[Node],
    record: &OutputRecord,
    profile: &Compiled,
    losses: &mut Vec<Loss>,
) -> Result<(), Refused> {
    let rules = &profile.profile.values;
    out.push(b'{');
    for (i, node) in nodes.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        match node {
            Node::Leaf(name, field) => {
                write_json_text(out, name);
                out.push(b':');
                let doc = match (field.part, record.value.as_ref()) {
                    (Part::Value, Some(Typed::Json(doc))) => Some(doc.clone()),
                    (Part::ContextDocument, _) => record
                        .context
                        .as_ref()
                        .and_then(|s| serde_json::to_string(s).ok()),
                    _ => None,
                };
                let embedded = match (doc, rules.json) {
                    (Some(doc), JsonRule::Embed) => embedded_json(&doc, rules),
                    _ => None,
                };
                match embedded {
                    // A JSON value is embedded; one that does not parse stays text.
                    Some(raw) => out.extend_from_slice(&raw),
                    None => {
                        let mut l = Losses {
                            field: &field.name,
                            out: losses,
                        };
                        write_json_cell(out, &part_cell(record, field, profile, &mut l)?, rules);
                    }
                }
            }
            Node::Object(name, children) => {
                write_json_text(out, name);
                out.push(b':');
                write_nodes(out, children, record, profile, losses)?;
            }
        }
    }
    out.push(b'}');
    Ok(())
}

/// The value of one address part: a record part's text, or a bound setting's value (already
/// written under the escape rule when it is a topic part).
fn address(
    record: &OutputRecord,
    profile: &Compiled,
    part: &AddressPart,
) -> Result<(String, bool), Refused> {
    let (part, path) = match part {
        AddressPart::Record { part, path } => (*part, path.clone()),
        AddressPart::Bound(value) => return Ok((value.clone(), true)),
        AddressPart::Setting { .. } => return Err(Refused::Address("unbound setting")),
    };
    let field = FieldRule {
        name: String::new(),
        part,
        path,
        column_type: None,
        role: None,
        kinds: None,
        max_bytes: None,
    };
    let mut ignored = Vec::new();
    let mut l = Losses {
        field: "",
        out: &mut ignored,
    };
    part_cell(record, &field, profile, &mut l)?
        .text()
        .map(|v| (v, false))
        .ok_or(Refused::Address("addressing part"))
}

fn bounded(size: usize, profile: &Compiled) -> Result<(), Refused> {
    if size > profile.limits.max_record_bytes {
        Err(Refused::TooLarge(size, profile.limits.max_record_bytes))
    } else {
        Ok(())
    }
}

/// The record as one JSON message under a `json` profile, addressed by the transport's
/// `addressing`.
///
/// # Errors
/// The profile is not a `json` profile, refuses the value's or record's kind, an addressing part
/// has no value, or the record is over its bound.
pub fn encode_message(
    record: &OutputRecord,
    profile: &Compiled,
    addressing: &Addressing,
) -> Result<EncodedMessage, Refused> {
    if profile.profile.family != Family::Json {
        return Err(Refused::Family(profile.profile.family));
    }
    let (_, tree, _) = fields_of(record, profile)?;
    let mut bytes = Vec::with_capacity(256);
    let mut losses = Vec::new();
    write_nodes(&mut bytes, tree, record, profile, &mut losses)?;
    bounded(bytes.len(), profile)?;
    addressing.check()?;
    let key = addressing
        .key
        .as_ref()
        .map(|p| address(record, profile, p).map(|(v, _)| v))
        .transpose()?;
    let topic = addressing
        .topic
        .iter()
        .map(|p| {
            address(record, profile, p).and_then(|(v, escaped)| {
                if escaped {
                    Ok(v)
                } else {
                    addressing.escape.apply(&v)
                }
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The key and the topic travel with the message: they count in its bound.
    bounded(
        bytes.len()
            + key.as_ref().map_or(0, String::len)
            + topic.iter().map(String::len).sum::<usize>(),
        profile,
    )?;
    Ok(EncodedMessage {
        bytes,
        key,
        topic,
        content_type: profile.profile.content_type.clone().unwrap_or_default(),
        audit: Audit::of(record, profile),
        losses,
    })
}

/// The record as named cells of their declared types, under a `row` profile.
///
/// # Errors
/// The profile is not a `row` profile, refuses the value's or record's kind, no value column
/// takes the value's kind, or the row is over its bound.
pub fn encode_row(record: &OutputRecord, profile: &Compiled) -> Result<TypedRow, Refused> {
    if profile.profile.family != Family::Row {
        return Err(Refused::Family(profile.profile.family));
    }
    let (shape, _, fields) = fields_of(record, profile)?;
    let tables = profile
        .profile
        .tables
        .as_ref()
        .ok_or(Refused::Family(Family::Row))?;
    let table = match shape {
        Shape::Reading => tables.readings.clone(),
        Shape::Context => tables.context.clone().ok_or(Refused::Kind("context"))?,
    };
    let kind = record.value.as_ref().map(kind_name);
    if let Some(kind) = kind
        && fields.iter().any(|f| f.part == Part::Value)
        && !fields.iter().any(|f| {
            f.kinds
                .as_ref()
                .is_some_and(|k| k.iter().any(|k| k == kind))
        })
    {
        return Err(Refused::Kind(kind));
    }
    let mut losses = Vec::new();
    let mut cells = Vec::with_capacity(fields.len());
    let mut size = 0usize;
    for f in fields {
        let declared = f.column_type.ok_or(Refused::Family(Family::Row))?;
        let takes = f
            .kinds
            .as_ref()
            .is_none_or(|k| kind.is_some_and(|kind| k.iter().any(|k| k == kind)));
        let cell = if f.part == Part::Value && !takes {
            Cell::Null(declared)
        } else {
            let mut l = Losses {
                field: &f.name,
                out: &mut losses,
            };
            match (part_cell(record, f, profile, &mut l)?, declared) {
                // Over the target's own cell limit: no value and a recorded loss, never cut.
                (c @ (Cell::Text(_) | Cell::Bytes(_)), t)
                    if f.max_bytes.is_some_and(|max| c.size() > max) =>
                {
                    l.add("the value is over the target's cell limit");
                    Cell::Null(t)
                }
                (Cell::Text(s), t)
                    if profile.profile.values.text_nul == TextNul::NoValue && s.contains('\0') =>
                {
                    l.add("the text holds NUL, which the target's text cannot");
                    Cell::Null(t)
                }
                (Cell::Text(s), ColumnType::Text) => Cell::Text(s),
                (c @ Cell::Bytes(_), ColumnType::Bytes) => c,
                (c, t) => c.widen(t).ok_or(Refused::Kind(kind.unwrap_or("value")))?,
            }
        };
        size += f.name.len() + cell.size();
        cells.push(RowCell {
            name: f.name.clone(),
            column_type: declared,
            role: f.role.unwrap_or(Role::Field),
            cell,
        });
    }
    bounded(size, profile)?;
    Ok(TypedRow {
        shape,
        table,
        cells,
        audit: Audit::of(record, profile),
        losses,
    })
}

fn sparkplug_datatype(
    cell: &Cell,
    kind: Option<&'static str>,
    sp: &SparkplugRules,
) -> Result<String, Refused> {
    let name = match (kind, cell.type_of()) {
        (Some(kind), _) => kind,
        (None, ColumnType::TimeMs) => "time",
        (None, t) => KIND_NAMES
            .iter()
            .copied()
            .find(|k| kind_type(k) == t && *k != "json")
            .unwrap_or("text"),
    };
    sp.datatypes.get(name).cloned().ok_or(Refused::Kind(
        KIND_NAMES
            .iter()
            .copied()
            .find(|k| *k == name)
            .unwrap_or("time"),
    ))
}

/// The record as Sparkplug metrics, under a `sparkplug` profile: the metric fields become
/// metrics (with the reading's source time), the property fields properties of the value metric,
/// and the value metric carries the Int32 quality property from the profile's quality language.
///
/// # Errors
/// The profile is not a `sparkplug` profile, has no datatype for a kind it writes, refuses a
/// kind, or the metrics are over their bound.
pub fn encode_metrics(record: &OutputRecord, profile: &Compiled) -> Result<MetricList, Refused> {
    let (Family::Sparkplug, Some(sp), Some(quality)) = (
        profile.profile.family,
        profile.profile.sparkplug.as_ref(),
        profile.quality.as_ref(),
    ) else {
        return Err(Refused::Family(profile.profile.family));
    };
    let (_, _, fields) = fields_of(record, profile)?;
    let mut losses = Vec::new();
    let mut metrics = Vec::new();
    let mut properties = Vec::new();
    let mut size = 0usize;
    for f in fields {
        let mut l = Losses {
            field: &f.name,
            out: &mut losses,
        };
        let value = part_cell(record, f, profile, &mut l)?;
        size += f.name.len() + value.size();
        if sparkplug_role(f) == Role::Property {
            // Never the value (refused at load): a part of its own natural type.
            properties.push(Property {
                name: f.name.clone(),
                datatype: sparkplug_datatype(&value, None, sp)?,
                value,
            });
            continue;
        }
        let datatype = match (f.part, record.value.as_ref()) {
            // No value: a null metric under the datatype its birth announced (the session's).
            (Part::Value, None) => None,
            (Part::Value, Some(v)) => Some(sparkplug_datatype(&value, Some(kind_name(v)), sp)?),
            _ => Some(sparkplug_datatype(&value, None, sp)?),
        };
        let mut own = Vec::new();
        if f.part == Part::Value
            && let Some(q) = record.quality
        {
            match quality.codes.get(&q) {
                Some(code) => own.push(Property {
                    name: quality.property.clone(),
                    datatype: sp.int32.clone(),
                    value: Cell::I32(*code),
                }),
                None => l.add("the quality class has no Sparkplug code"),
            }
        }
        metrics.push(Metric {
            name: f.name.clone(),
            datatype,
            is_null: matches!(value, Cell::Null(_)),
            value,
            timestamp_ms: record.source_time_ms.or(record.observed_time_ms),
            alias: None,
            properties: own,
        });
    }
    // A profile with properties has its value metric (checked at load).
    if let Some(first) = metrics.iter_mut().find(|m| m.name == value_metric(fields)) {
        first.properties.extend(properties);
    }
    bounded(size, profile)?;
    Ok(MetricList {
        metrics,
        audit: Audit::of(record, profile),
        losses,
    })
}

fn value_metric(fields: &[FieldRule]) -> &str {
    fields
        .iter()
        .find(|f| f.part == Part::Value)
        .map_or("", |f| f.name.as_str())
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A value metric whose record carries no value goes out null under the datatype its birth
    /// announced (the session's), never under a guessed one.
    #[test]
    fn a_value_metric_without_a_value_is_null_and_takes_its_birth_datatype() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let settings = std::fs::read_to_string(root.join("config/output-formats.toml")).unwrap();
        let formats = Formats::new(&settings, &root.join("context/languages"))
            .unwrap()
            .with_sparkplug_datatypes(kyubi_sparkplug::DataType::value_kinds());
        let text = std::fs::read_to_string(root.join("context/formats/sparkplug-b.toml")).unwrap();
        let profile = formats.load(text.as_bytes()).unwrap();
        let (encoding, payload) = crate::seal::seal(&Typed::F64(1.0));
        let reading = kyubi_core::RawReading {
            channel: kyubi_core::SourceChannel {
                device: kyubi_core::DeviceId::new("d").unwrap(),
                adapter: "fixture".into(),
                address: kyubi_core::ChannelAddress::new("a").unwrap(),
                encoding,
            },
            payload,
            run: kyubi_core::RunId::new(1),
            t_wall: kyubi_core::TimestampMs::new(2),
            t_mono: kyubi_core::MonoNs::new(0),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        };
        let envelope = Envelope::seal(
            kyubi_core::SeqId::new(1).unwrap(),
            kyubi_core::Hash32::from_bytes([0; 32]),
            kyubi_core::Record::RawPayload(reading),
        );
        let log = LogId::raw(kyubi_core::EdgeId::new("site").unwrap());
        let contract = ContractRef {
            name: "c".into(),
            version: 1,
        };
        let mut read = ReadContext::new(log, Sources::default());
        let mut record = OutputRecord::from_envelope(&envelope, contract, &mut read).unwrap();
        record.value = None;
        let list = encode_metrics(&record, &profile).unwrap();
        let m = &list.metrics()[0];
        assert!(m.is_null());
        assert_eq!(m.datatype(), None, "not a guessed String");
    }
}
