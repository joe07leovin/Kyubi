//! The outbound half of the CLR (hole 60; the profile format is context/formats/README.md, the
//! row rules docs/designs/output-tables.md): one output record read from the sealed log, one
//! write profile (data) that says how each field and each value kind is written, and three
//! sealed output forms only this module can build. A transport sends what it is given; it never
//! renders a value, builds a body or reads the record itself.
//!
//! - [`EncodedMessage`]: bytes, the addressing values and the audit set, for message transports
//!   (brokers, topics and posts).
//! - [`TypedRow`]: named cells of a fixed declared type and role, for schema-bound targets (SQL
//!   databases, columnar files, time-series stores) whose own driver writes the cells; it says which shape (readings or
//!   context) and which table it is.
//! - [`MetricList`]: metrics with their codec's datatype name, source time and properties;
//!   framing, births and sequence numbers stay in the transport's session code, which maps the
//!   datatype names to their codes (one table, the codec's, whose names and the kinds they
//!   carry are injected through [`Formats::with_metric_datatypes`] and checked when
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
//!     log_name: String::new(),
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
//!         kind_name: None::<String>,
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
//!         gap: None::<kyubi_core::DataGap>,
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

mod documents;
mod model;
pub use documents::{DocumentGroup, DocumentLayout, encode_documents};
pub use model::{ModelRow, ModelSet, encode_model, shape_digest};
mod templates;
pub(crate) use templates::build as encode_templates;
pub use templates::{
    TemplateBinding, TemplateFacts, TemplateInstance, TemplateKind, TemplateMember, TemplateModel,
    TemplateOutcome, TemplatePoint, TemplatePoints, TemplateProperties, TemplateRefused,
    TemplateRules, UnrecordedProperties,
};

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

    pub fn log(&self) -> &LogId {
        &self.log
    }

    /// The record in force the host hands a reader that resumes mid-log (the newest context
    /// record sealed before where delivery resumes, from the sealed log): in force for every
    /// record read after its position, as if the log had been read from its start. A record
    /// that is another log's (its site is not this log's, or a first record not on this log's
    /// genesis), not a context record, or older than the context already in force is not taken:
    /// the readings after it then say why they have no context, never resolve a wrong one.
    #[must_use]
    pub fn resumed(mut self, envelope: &Envelope) -> Self {
        let taken = (|| {
            envelope
                .site(&self.log)
                .map_err(|_| "the record in force is from another log")?;
            if envelope.id() == SeqId::FIRST && *envelope.prev_hash() != self.log.genesis() {
                return Err("the record in force is from another log");
            }
            let snapshot = envelope
                .open::<Snapshot>()
                .ok_or("the record in force is not a context record")?
                .map_err(|_| "the record in force does not open")?;
            let position = envelope.id().get();
            if self
                .in_force
                .as_ref()
                .is_some_and(|f| f.position > position)
            {
                return Err("a newer context than the record in force is already held");
            }
            Ok((snapshot, position))
        })();
        match taken {
            Ok((snapshot, position)) => self.held(&snapshot, position),
            Err(reason) => self.refused = Some(reason),
        }
        self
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
    kind_name: Option<String>,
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
    gap: Option<kyubi_core::DataGap>,
    context: Option<Snapshot>,
    /// The thing this record's context set is written about, when it is sent per thing.
    thing: Option<String>,
    index: Result<Arc<ContextIndex>, &'static str>,
    contract: ContractRef,
    /// The measure the reading's channel measures, as the output's composition root gave it.
    measure: Option<crate::measures::Measured>,
    /// The number and labels version its label is written to the labels table under, when this
    /// is the first reading of it the target does not hold yet.
    labelled: Option<(u64, String)>,
}

/// Which written shape a record is: a reading, a context set or a gap; or a label row, written
/// beside the first reading of a measure's label the target does not hold yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// A reading (a fold receipt included), written with the profile's `field`s.
    Reading,
    /// A context set, written with the profile's `context_field`s.
    Context,
    /// A gap (values of a channel may be missing), written with the profile's `gap_field`s.
    Gap,
    /// A measure's label in the output's language, written with the profile's `label_field`s
    /// to its labels table: never a record of its own, always beside the reading that first
    /// carries it.
    Label,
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
            kind_name: envelope.record().kind().name().map(str::to_owned),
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
            gap: None,
            context,
            thing: None,
            index: read.at(position),
            contract,
            measure: None,
            labelled: None,
        };
        if let kyubi_core::Record::DataGap(gap) = envelope.record() {
            record.shape = Some(Shape::Gap);
            record.point_id = Some(gap.channel.to_string());
            // Seen by this host when it was detected; what may be missing is of no good quality.
            record.observed_time_ms = Some(gap.detected_at.get());
            record.quality = Some(QualityClass::Bad.code());
            record.gap = Some(gap.clone());
        }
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

    /// The same record, a reading carrying its channel's measure (one lookup by its point id in
    /// what the output's composition root gave): any other record is unchanged.
    #[must_use]
    pub fn measured(mut self, measures: &crate::measures::Measures) -> Self {
        if self.shape == Some(Shape::Reading) {
            self.measure = self
                .point_id
                .as_deref()
                .and_then(|point| measures.of(point))
                .cloned();
        }
        self
    }

    /// The reading's measure, when its channel has one.
    pub fn measure(&self) -> Option<&crate::measures::Measured> {
        self.measure.as_ref()
    }

    /// The same record, its measure's label written to the labels table under `number` (in the
    /// labels `version`) beside it.
    #[must_use]
    pub(crate) fn labelled(mut self, number: u64, version: &str) -> Self {
        if self.measure.is_some() {
            self.labelled = Some((number, version.to_owned()));
        }
        self
    }

    /// The same record, a context set holding only the things `ids` names and what they refer
    /// to ([`Snapshot::admitted`]): what an output whose selection admits those things writes.
    /// Any other record is unchanged.
    #[must_use]
    pub fn admitted(mut self, ids: &std::collections::BTreeSet<String>) -> Self {
        if let Some(snapshot) = &self.context {
            self.context = Some(snapshot.admitted(ids));
        }
        self
    }

    /// A context set as one record per thing of type `entity` it holds or closes (in identity
    /// order), each holding that thing and the rows that refer to it ([`Snapshot::of_thing`]),
    /// its [`Part::Thing`] the thing's identity: what a transport that keeps one message per
    /// thing (a retained topic per asset) sends. A set with no thing of that type is no record;
    /// any other record is itself.
    #[must_use]
    pub fn each(&self, entity: &str) -> Vec<Self> {
        let Some(snapshot) = &self.context else {
            return vec![self.clone()];
        };
        let ids: std::collections::BTreeSet<String> = snapshot
            .rows()
            .into_iter()
            .chain(snapshot.closed.iter().cloned())
            .filter(|row| row.entity == entity)
            .map(|row| row.id)
            .collect();
        ids.into_iter()
            .map(|id| {
                let mut record = self.clone();
                record.context = Some(snapshot.of_thing(&id));
                record.thing = Some(id);
                record
            })
            .collect()
    }

    /// Record kind code.
    pub fn kind(&self) -> u8 {
        self.kind
    }
    /// Record kind name (the kinds table's, or a named kind's); `None` for a code no table
    /// lists.
    pub fn kind_name(&self) -> Option<&str> {
        self.kind_name.as_deref()
    }
    /// A reading, a context set or a gap; `None` for any other record (written by no field: a
    /// profile declares it not sent, or it is refused).
    pub fn shape(&self) -> Option<Shape> {
        self.shape
    }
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
    Site,
    /// Site's signed name.
    SiteName,
    /// Log genesis identity.
    Log,
    LogName,
    Position,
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
    Device,
    /// Native point address.
    Point,
    /// Stable channel identity.
    PointId,
    Value,
    ValueKind,
    /// Quality class code.
    Quality,
    /// Native status bits.
    NativeStatus,
    Unit,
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
    /// The thing a context message is about, when its transport's addressing sends a context set
    /// as one message per thing (`each`); no value otherwise.
    Thing,
    /// A gap's cause, by its code (the kinds table's `gap_cause`).
    GapCause,
    /// When a gap's channel was last seen (the start of what may be missing).
    GapFrom,
    /// When the gap was detected.
    GapDetected,
    /// How many values a gap counts as lost (only a gap that counts them; else no value).
    GapLost,
    Contract,
    ContractVersion,
    /// The permanent number of the meaning the reading's channel measures (the thesaurus).
    Measure,
    /// That measure's label in the output's language.
    MeasureLabel,
    /// The step that supplied that label (`output`, `site`, `dictionary`, `alias`).
    MeasureLabelSource,
    /// A label row's language (empty for the dictionary's own wording).
    MeasureLanguage,
    /// A label row's number: after the last one of its meaning and language.
    LabelSequence,
    /// A label row's labels version: a digest of the labels written together.
    LabelsVersion,
    /// When a label row's label took effect: its sealed label-in-force time.
    LabelSince,
    /// A plant-model row's log (`model_field`s only).
    ModelLog,
    /// A plant-model row's thing identity.
    ModelId,
    /// The revision that introduced a plant-model row's meaning.
    ModelVersion,
    /// A plant-model row's edition slot, when it has one.
    ModelEdition,
    /// A plant-model row's inclusive start.
    ModelValidFrom,
    /// A plant-model row's exclusive end; no value while it holds.
    ModelValidTo,
    /// A digest of a plant-model row's attributes.
    ModelSignature,
}

impl Part {
    /// A part only a plant-model row has.
    fn of_model(self) -> bool {
        matches!(
            self,
            Self::ModelLog
                | Self::ModelId
                | Self::ModelVersion
                | Self::ModelEdition
                | Self::ModelValidFrom
                | Self::ModelValidTo
                | Self::ModelSignature
        )
    }

    /// A part only a gap has.
    fn of_gap(self) -> bool {
        matches!(
            self,
            Self::GapCause | Self::GapFrom | Self::GapDetected | Self::GapLost
        )
    }

    /// A part only a label row has.
    fn of_label(self) -> bool {
        matches!(
            self,
            Self::MeasureLanguage | Self::LabelSequence | Self::LabelsVersion | Self::LabelSince
        )
    }

    /// A reading's measure: written in the reading and in its label row.
    fn of_measure(self) -> bool {
        matches!(
            self,
            Self::Measure | Self::MeasureLabel | Self::MeasureLabelSource
        )
    }

    /// Whether a field of `shape` may write this part: a shape's own parts and the parts every
    /// record has (a gap also its channel's identity and device; a label row its reading's
    /// measure).
    fn fits(self, shape: Shape) -> bool {
        if self.of_model() {
            return false;
        }
        if self.of_label() {
            return shape == Shape::Label;
        }
        match shape {
            Shape::Reading => !self.of_context_record() && !self.of_gap(),
            Shape::Label => {
                self.of_measure()
                    || (!self.of_reading() && !self.of_context_record() && !self.of_gap())
            }
            Shape::Context => !self.of_reading() && !self.of_gap(),
            // A gap's value is no value and its quality bad (what may be missing is not known);
            // its channel's unit is its point's.
            Shape::Gap => {
                !self.of_context_record()
                    && (self.of_gap()
                        || !self.of_reading()
                        || matches!(
                            self,
                            Self::PointId | Self::Value | Self::Quality | Self::Unit
                        ))
            }
        }
    }

    /// A part only a context record has.
    fn of_context_record(self) -> bool {
        matches!(
            self,
            Self::ContextVersion
                | Self::ContextValidFrom
                | Self::ContextDocument
                | Self::ContextThings
                | Self::Thing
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
                | Self::Measure
                | Self::MeasureLabel
                | Self::MeasureLabelSource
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BytesRule {
    /// As the bytes themselves, where the format carries bytes (rows, metrics).
    Raw,
    /// Standard base64 text.
    Base64,
    /// Lower-case hex text.
    Hex,
    /// Not written: the reading is refused and recorded as a loss at signing.
    Refuse,
}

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
    /// As it is, in a format that carries it (metrics, rows).
    Keep,
    /// As no value, recorded as a loss with the record.
    NoValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueRules {
    /// Large integers (JSON formats only).
    pub large_integers: LargeIntegers,
    /// With `large_integers = "text"`: integers beyond ±2^bits are written as text (53 for
    /// readers that keep IEEE doubles, as JavaScript does).
    pub safe_integer_bits: u32,
    pub bytes: BytesRule,
    pub json: JsonRule,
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
    /// (a database whose `text` refuses it): the insert never fails on it.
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
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    /// Single-precision float.
    F32,
    /// Double-precision float.
    F64,
    Text,
    Bytes,
    /// Milliseconds since the Unix epoch.
    TimeMs,
}

impl ColumnType {
    /// The type's name as a profile spells it (`i64`, `time_ms`): what its serde form is.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::Text => "text",
            Self::Bytes => "bytes",
            Self::TimeMs => "time_ms",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// An identifying column (a time-series tag).
    Tag,
    /// A value column (a time-series field).
    Field,
    /// The record's time column.
    Time,
    Metric,
    /// A property of the profile's value metric.
    Property,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldRule {
    /// The output name (a dotted name nests in JSON).
    pub name: String,
    pub part: Part,
    /// For `part = "context"`: the path from the context root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Row profiles: the column's declared type.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub column_type: Option<ColumnType>,
    /// Row and metrics profiles: the field's role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Row value columns: the value kinds written to this column (others leave it null).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<String>>,
    /// Row text and bytes columns: the most bytes the target holds in one cell (its own limit,
    /// as data); a longer value is no value and a recorded loss, never cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
    /// Row label fields: part of the labels table's own key. Two rows never share the key's
    /// cells, so two hosts writing at once can never give two labels one number.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
}

/// The output form a profile produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// A JSON document per record ([`EncodedMessage`]).
    Json,
    /// Named typed cells ([`TypedRow`]).
    Row,
    /// Named, typed metrics with properties ([`MetricList`]).
    Metrics,
}

/// A metrics profile's datatype names per value kind (the names its codec writes; the codec,
/// injected by the output's composition root, maps them to its codes), and the language whose
/// quality table the quality property uses. The CLR holds no datatype table of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricRules {
    /// Value kind name (`i64`, `text`, ... and `time`) → the codec's datatype name.
    pub datatypes: BTreeMap<String, String>,
    /// The datatype name of an Int32 property.
    pub int32: String,
    /// The language (context/languages/<name>.json) whose numeric quality rule gives the
    /// property's name and the code each quality class is sent as: one table, read and write.
    pub quality_language: String,
    /// The quality class code (1 good, 2 uncertain, 3 bad, `kyubi_core::QualityClass`) a value
    /// metric carries when its reading says none; none: no quality property is sent then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent_quality: Option<u8>,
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
    pub readings: String,
    /// The table of context sets (a profile with context fields names it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// The table of gaps (a profile with gap fields names it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaps: Option<String>,
    /// The table of measure labels (a profile with label fields names it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<String>,
}

/// A write profile: how one output format writes a record. Data, versioned, fingerprinted.
///
/// Fingerprint rule: the digest covers the parsed profile without its `label`; a field added to
/// this type later is an `Option` left out when absent, so existing profiles keep their digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteProfile {
    pub id: String,
    /// Released version.
    pub version: u64,
    /// What the screens show.
    pub label: String,
    pub family: Family,
    /// The content type of an encoded message (family `json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    pub values: ValueRules,
    /// Metric datatypes and quality (family `metrics` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<MetricRules>,
    /// The template model a metrics output publishes: where its facts live in a context set,
    /// the engineering properties and the birth metric of a point with no record yet (family
    /// `metrics` only; [`TemplateModel`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub templates: Option<TemplateRules>,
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
    /// A context record's fields, in output order; none: context records are not written (the
    /// profile declares them not sent, or they are refused, a loss).
    #[serde(
        default,
        rename = "context_field",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub context_fields: Vec<FieldRule>,
    /// A gap's fields, in output order; none: gaps are not written (declared not sent, or
    /// refused).
    #[serde(default, rename = "gap_field", skip_serializing_if = "Vec::is_empty")]
    pub gap_fields: Vec<FieldRule>,
    /// The metadata cells of a plant-model row (row profiles), in output order: one row per
    /// meaning of each thing of a context set, beside the context set's own row, its attributes
    /// following as text cells. Each name is the role an output maps the cell by. None: the
    /// format writes no plant-model rows.
    #[serde(default, rename = "model_field", skip_serializing_if = "Vec::is_empty")]
    pub model_fields: Vec<FieldRule>,
    /// A label row's fields (row profiles), in output order: one row per measure label the
    /// target does not hold yet, beside the reading that first carries it; none: no labels table
    /// (each reading still carries its measure's number and label where its fields say so).
    #[serde(default, rename = "label_field", skip_serializing_if = "Vec::is_empty")]
    pub label_fields: Vec<FieldRule>,
    /// The record kinds (the kinds table's names) this format declares it does not send, each
    /// with why, which the screens show. Nothing is dropped silently: a record no field writes
    /// and this does not name is refused (a recorded loss the host sets aside).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub not_sent: BTreeMap<String, String>,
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
    /// Most bytes of a profile's canonical form (what its fingerprint covers and record kind 42
    /// seals): a profile whose canonical form is longer does not load.
    pub max_canonical_bytes: usize,
    /// Most bytes of one encoded record (message bytes, or the cells' sizes of a row or metrics).
    pub max_record_bytes: usize,
    /// Most bytes of a metric language document a profile reads its quality table from.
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
            l.max_canonical_bytes,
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

/// The one loading path of write profiles: the limits from settings, the folder the metric
/// languages are read from, the context model context paths are checked against (the selected
/// packs' shapes) and the datatype names a metrics codec writes, both injected by the
/// composition root (a port: the CLR names no codec).
#[derive(Debug, Clone)]
pub struct Formats {
    limits: OutputLimits,
    /// Where metric languages are read from; `None` for an output that writes no metrics (its
    /// metrics profile does not load).
    languages: Option<PathBuf>,
    /// Languages the output's composition root carries itself (its pinned copies), by name;
    /// read before the languages folder.
    carried: BTreeMap<String, String>,
    model: BTreeMap<String, Definition>,
    /// The codec's datatype name → the value kind it carries (`time` for a date-time).
    datatypes: BTreeMap<String, String>,
    /// The value kinds (and `time`) the codec's metric properties carry.
    property_kinds: std::collections::BTreeSet<String>,
    /// The codec's datatype name → its code (what a template definition's version covers).
    codes: BTreeMap<String, u32>,
}

impl Formats {
    /// Profiles loaded under `settings` (an output-formats settings document), reading languages
    /// from `languages` (context/languages); no context model and no metric datatypes yet.
    ///
    /// # Errors
    /// The settings do not read.
    pub fn new(settings: &str, languages: &Path) -> Result<Self, Error> {
        Ok(Self {
            languages: Some(languages.to_owned()),
            ..Self::without_languages(settings)?
        })
    }

    /// Profiles loaded under `settings` for an output that writes messages or rows only: no
    /// languages folder is read, so a metrics profile does not load through it.
    ///
    /// # Errors
    /// The settings do not read.
    pub fn without_languages(settings: &str) -> Result<Self, Error> {
        Ok(Self {
            limits: OutputLimits::from_settings(settings)?,
            languages: None,
            carried: BTreeMap::new(),
            model: BTreeMap::new(),
            datatypes: BTreeMap::new(),
            property_kinds: std::collections::BTreeSet::new(),
            codes: BTreeMap::new(),
        })
    }

    /// The context model (entity → declared attributes and references) context paths are
    /// checked against; with none, a profile that writes context does not load.
    #[must_use]
    pub fn with_context_model(mut self, model: BTreeMap<String, Definition>) -> Self {
        self.model = model;
        self
    }

    /// The language `name` (its `context/languages/<name>.json` document, `text`) as the output
    /// carries it: an output with no languages folder reads its metric language from here.
    #[must_use]
    pub fn with_language(mut self, name: &str, text: &str) -> Self {
        self.carried.insert(name.to_owned(), text.to_owned());
        self
    }

    /// What a metrics codec writes, injected by the output's composition root: each datatype a
    /// value is written as with the value kind it carries (`("Int16", "i16")`, `("DateTime",
    /// "time")`, ...), and the kinds a metric property can carry. A profile's datatype must
    /// carry its kind as the profile writes it, and a property only a kind the codec's
    /// properties carry. With none, a metrics profile does not load.
    #[must_use]
    pub fn with_metric_datatypes<'a>(
        mut self,
        datatypes: impl IntoIterator<Item = (&'a str, &'a str)>,
        property_kinds: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        self.datatypes = datatypes
            .into_iter()
            .map(|(name, kind)| (name.to_owned(), kind.to_owned()))
            .collect();
        self.property_kinds = property_kinds.into_iter().map(str::to_owned).collect();
        self
    }

    /// The code a metrics codec numbers each datatype by (`("Int16", 2)`, ...), injected by
    /// the output's composition root beside [`Formats::with_metric_datatypes`]: a template
    /// definition's version covers its members' codes. With none, a profile that writes
    /// templates does not load.
    #[must_use]
    pub fn with_metric_codes<'a>(
        mut self,
        codes: impl IntoIterator<Item = (&'a str, u32)>,
    ) -> Self {
        self.codes = codes
            .into_iter()
            .map(|(name, code)| (name.to_owned(), code))
            .collect();
        self
    }

    pub fn limits(&self) -> OutputLimits {
        self.limits
    }

    /// Load and compile a profile document.
    ///
    /// # Errors
    /// Malformed, over its bounds, a field name empty or repeated, a nesting conflict (a name
    /// both a leaf and an object, or one object's fields not listed together), a rule the family
    /// cannot carry, a context path the context model does not hold, a metrics profile without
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
        if let Some(text) = self.carried.get(name) {
            if text.len() > limit.get() {
                return Err(Error::Budget("language"));
            }
            return Ok(text.clone());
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

/// The quality property of a metric language: its name and the code each class is sent as,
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
            .map_err(|_| Error::Document("the metric language does not read"))?;
        let rule = language
            .quality
            .into_iter()
            .find(|r| r.table.0.iter().all(|(k, _)| k.parse::<i32>().is_ok()))
            .ok_or(Error::Document(
                "the metric language has no numeric quality rule",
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
    /// The canonical form the digest covers ([`canonical_form`]): what record kind 42 seals.
    canonical: Vec<u8>,
    tree: Vec<Node>,
    context_tree: Vec<Node>,
    gap_tree: Vec<Node>,
    quality: Option<QualityCodes>,
    limits: OutputLimits,
    /// The codec's code per datatype name, for a profile that writes templates.
    codes: BTreeMap<String, u32>,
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
        | Part::Thing
        | Part::Contract => C::Text,
        Part::Position
        | Part::MessageCount
        | Part::ContractVersion
        | Part::ContextThings
        | Part::GapLost => C::U64,
        Part::Kind | Part::Quality | Part::GapCause => C::U8,
        Part::NativeStatus | Part::Measure => C::U32,
        Part::ModelLog
        | Part::ModelId
        | Part::ModelVersion
        | Part::ModelEdition
        | Part::ModelSignature => C::Text,
        Part::ModelValidFrom | Part::ModelValidTo => C::TimeMs,
        Part::MeasureLabel
        | Part::MeasureLabelSource
        | Part::MeasureLanguage
        | Part::LabelsVersion => C::Text,
        Part::LabelSequence => C::U64,
        Part::LabelSince => C::TimeMs,
        Part::SourceTime
        | Part::ObservedTime
        | Part::Time
        | Part::ContextValidFrom
        | Part::GapFrom
        | Part::GapDetected => C::TimeMs,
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

/// A profile document read, within its byte bound: the one parse a load and a fingerprint share.
fn parse_profile(bytes: &[u8], limits: OutputLimits) -> Result<WriteProfile, Error> {
    if bytes.len() > limits.max_profile_bytes {
        return Err(Error::Budget("write profile bytes"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Document("profile is not UTF-8"))?;
    toml::from_str(text).map_err(|_| Error::Document("write profile does not read"))
}

/// The quality table a metrics profile writes from (its language's numeric quality rule); none
/// for any other family.
fn quality_of(profile: &WriteProfile, formats: &Formats) -> Result<Option<QualityCodes>, Error> {
    match (profile.family, &profile.metrics) {
        (Family::Metrics, None) => Err(Error::Document(
            "a metrics profile names its datatypes and quality language",
        )),
        (Family::Metrics, Some(sp)) => Ok(Some(QualityCodes::from_language(
            &formats.language(&sp.quality_language)?,
        )?)),
        (_, Some(_)) => Err(Error::Document("only a metrics profile has metric rules")),
        _ => Ok(None),
    }
}

/// The canonical form a profile's fingerprint covers (context/formats/README.md, "Fingerprint";
/// ADR 0002 amendment 17): the parsed profile without its label, as JSON in its declared field
/// order, then, for a metrics profile, the quality table it writes from. At most
/// `max_canonical_bytes`, so every profile that loads can be sealed (record kind 42).
fn canonical_form(
    profile: &WriteProfile,
    quality: Option<&QualityCodes>,
    limits: OutputLimits,
) -> Result<Vec<u8>, Error> {
    let mut canonical = profile.clone();
    canonical.label = String::new();
    let mut canonical = serde_json::to_vec(&canonical)
        .map_err(|_| Error::Document("write profile does not serialise"))?;
    // The quality table a metrics profile writes from is part of what it means.
    if let Some(q) = quality {
        canonical.extend_from_slice(&q.canonical());
    }
    if canonical.len() > limits.max_canonical_bytes {
        return Err(Error::Budget("write profile canonical bytes"));
    }
    Ok(canonical)
}

impl Formats {
    /// A profile document's canonical form and fingerprint, as [`Compiled::record`] gives them,
    /// without compiling it: no context model and no codec's datatypes are needed, so a host
    /// that runs no output (the one that signs contracts) reads exactly the fingerprint the
    /// output's own writer has. A metrics profile still reads its quality language.
    ///
    /// # Errors
    /// The document is over its bound or does not read, its quality language does not read, or
    /// its canonical form is over `max_canonical_bytes`.
    pub fn canonical(&self, profile: &[u8]) -> Result<crate::profile_record::FormatProfile, Error> {
        let profile = parse_profile(profile, self.limits)?;
        let quality = quality_of(&profile, self)?;
        let canonical = canonical_form(&profile, quality.as_ref(), self.limits)?;
        Ok(crate::profile_record::FormatProfile::sealing(
            format!("{}@{}", profile.id, profile.version),
            canonical,
        ))
    }
}

impl Compiled {
    /// Load and compile a profile document through `formats` (only [`Formats::load`] calls it).
    fn load(bytes: &[u8], formats: &Formats) -> Result<Self, Error> {
        Self::new(parse_profile(bytes, formats.limits)?, formats)
    }

    fn new(profile: WriteProfile, formats: &Formats) -> Result<Self, Error> {
        let limits = formats.limits;
        // A profile writes something: a reading's fields, or (a documents profile) only a
        // context set's, or a gap's.
        if profile.fields.is_empty()
            && profile.context_fields.is_empty()
            && profile.gap_fields.is_empty()
        {
            return Err(Error::Document("a write profile writes at least one field"));
        }
        if profile.fields.len()
            + profile.context_fields.len()
            + profile.gap_fields.len()
            + profile.label_fields.len()
            + profile.model_fields.len()
            > limits.max_fields
        {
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
        if let (Family::Metrics, Some(sp)) = (family, &profile.metrics) {
            let carried = |name: &str| {
                formats
                    .datatypes
                    .get(name)
                    .map(String::as_str)
                    .ok_or(Error::Document(
                        "a metric datatype name is not one the codec writes",
                    ))
            };
            for (kind, name) in &sp.datatypes {
                if carried(name)? != written_kind(kind, values)? {
                    return Err(Error::Document(
                        "a metric datatype does not carry its kind as the profile writes it",
                    ));
                }
            }
            if carried(&sp.int32)? != "i32" {
                return Err(Error::Document(
                    "the quality property's datatype carries no Int32",
                ));
            }
            if sp
                .absent_quality
                .is_some_and(|q| QualityClass::from_code(q).is_none())
            {
                return Err(Error::Document(
                    "the quality of a reading that says none is no quality class",
                ));
            }
        }
        let quality = quality_of(&profile, formats)?;
        if let Some(codes) = &quality
            && text_bound(&codes.property, limits).is_err()
        {
            return Err(Error::Budget("quality property name"));
        }
        let codes = match &profile.templates {
            Some(rules) => {
                templates::validate(rules, family, profile.metrics.as_ref(), formats)?;
                formats.codes.clone()
            }
            None => BTreeMap::new(),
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
                    || t.gaps.as_deref() == Some("")
                    || t.gaps.is_some() == profile.gap_fields.is_empty()
                    || t.labels.as_deref() == Some("")
                    || t.labels.is_some() == profile.label_fields.is_empty()
                {
                    return Err(Error::Document(
                        "a row profile names its readings table, and a context, gaps or labels table when it writes those rows",
                    ));
                }
            }
            (_, Some(_)) => return Err(Error::Document("only a row profile names tables")),
            _ => {}
        }
        if !profile.label_fields.is_empty() && family != Family::Row {
            return Err(Error::Document("only a row profile writes label rows"));
        }
        // A key is a labels table's own: what keeps two hosts from giving two labels one number.
        let keyed = |part: Part| profile.label_fields.iter().any(|f| f.key && f.part == part);
        if profile
            .fields
            .iter()
            .chain(&profile.context_fields)
            .chain(&profile.gap_fields)
            .any(|f| f.key)
            || (!profile.label_fields.is_empty()
                && ![Part::Measure, Part::MeasureLanguage, Part::LabelSequence]
                    .into_iter()
                    .all(keyed))
        {
            return Err(Error::Document(
                "a labels table is keyed by the measure, its language and the label's number, and only a labels table names a key",
            ));
        }
        let check = |f: &FieldRule, shape: Shape| -> Result<(), Error> {
            if !f.part.fits(shape) {
                return Err(Error::Document(
                    "a field writes only its own record's parts (a reading's, a context set's or a gap's)",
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
                Family::Metrics => {
                    if f.column_type.is_some() || f.kinds.is_some() {
                        return Err(Error::Document("a metric field has no type or kinds"));
                    }
                    if matches!(f.role, Some(Role::Tag | Role::Field | Role::Time)) {
                        return Err(Error::Document(
                            "a metrics profile field is a metric or a property",
                        ));
                    }
                    if metric_role(f) == Role::Property {
                        if f.part == Part::Value {
                            return Err(Error::Document("the value is a metric, never a property"));
                        }
                        // Only what the codec's properties carry (injected, never known here).
                        let kind = natural_type(f.part, values).map(column_kind);
                        if !kind.is_some_and(|k| formats.property_kinds.contains(k)) {
                            return Err(Error::Document(
                                "a metric property carries a kind the codec's properties cannot",
                            ));
                        }
                    }
                }
            }
            Ok(())
        };
        let tree = build_tree(&profile.fields, family, limits, |f| {
            check(f, Shape::Reading)
        })?;
        let context_tree = build_tree(&profile.context_fields, family, limits, |f| {
            check(f, Shape::Context)
        })?;
        let gap_tree = build_tree(&profile.gap_fields, family, limits, |f| {
            check(f, Shape::Gap)
        })?;
        // Label rows are rows only: their fields are checked, no JSON tree is kept.
        build_tree(&profile.label_fields, family, limits, |f| {
            check(f, Shape::Label)
        })?;
        // Plant-model rows are rows only: their metadata cells are model parts of a declared
        // type that holds them, each named once.
        // A row profile writes them as rows; a JSON profile as the rows of its documents
        // ([`encode_documents`]).
        if !profile.model_fields.is_empty() && family == Family::Metrics {
            return Err(Error::Document(
                "only a row or JSON profile writes plant-model rows",
            ));
        }
        let mut named = std::collections::BTreeSet::new();
        for f in &profile.model_fields {
            let declared = f
                .column_type
                .ok_or(Error::Document("a model field declares its column type"))?;
            let natural = natural_type(f.part, values).filter(|_| f.part.of_model());
            if natural.is_none_or(|natural| !widens(natural, declared))
                || f.path.is_some()
                || f.kinds.is_some()
                || f.key
                || matches!(f.role, Some(Role::Metric | Role::Property))
                || f.max_bytes.is_some_and(|max| {
                    max == 0 || !matches!(declared, ColumnType::Text | ColumnType::Bytes)
                })
                || !named.insert(f.name.as_str())
            {
                return Err(Error::Document(
                    "a model field writes a model part into a column that holds it, under a name used once",
                ));
            }
        }
        for (kind, why) in &profile.not_sent {
            // The words are bounded with the whole profile (`max_profile_bytes`).
            if kind.is_empty() || why.trim().is_empty() {
                return Err(Error::Document(
                    "a kind not sent is named, with why in words",
                ));
            }
        }
        check_native(&profile)?;
        for fields in [
            &profile.fields,
            &profile.context_fields,
            &profile.gap_fields,
            &profile.label_fields,
        ] {
            if family == Family::Row
                && fields.iter().filter(|f| f.role == Some(Role::Time)).count() > 1
            {
                return Err(Error::Document("a row has at most one time column"));
            }
            if family == Family::Metrics
                && fields.iter().any(|f| metric_role(f) == Role::Property)
                && !fields
                    .iter()
                    .any(|f| f.part == Part::Value && metric_role(f) == Role::Metric)
            {
                return Err(Error::Document(
                    "properties need the value metric they belong to",
                ));
            }
        }
        let canonical = canonical_form(&profile, quality.as_ref(), limits)?;
        let digest = kyubi_fs::hex::encode(&Sha256::digest(&canonical));
        Ok(Self {
            profile,
            digest,
            canonical,
            tree,
            context_tree,
            gap_tree,
            quality,
            limits,
            codes,
        })
    }

    pub fn profile(&self) -> &WriteProfile {
        &self.profile
    }

    /// The fingerprint of the profile's canonical form (parsed, without its label: the same on
    /// every platform and through a relabel).
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// The record that seals this profile in the log (kind 42, `FormatProfile`): its cite, its
    /// digest and exactly the canonical bytes the digest covers.
    #[must_use]
    pub fn record(&self) -> crate::profile_record::FormatProfile {
        crate::profile_record::FormatProfile::sealing(self.cite(), self.canonical.clone())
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
            Shape::Gap => &self.profile.gap_fields,
            Shape::Label => &self.profile.label_fields,
        }
        .iter()
        .map(|f| f.name.as_str())
    }

    /// [`Self::emitted`] with each field's record part, by the part's data name (`value`,
    /// `time`, ...): what a reader of this profile's output (a generated screen) takes a part
    /// from. A context field names its path too, so only the plain parts are given.
    pub fn written(&self, shape: Shape) -> impl Iterator<Item = (String, &str)> {
        match shape {
            Shape::Reading => &self.profile.fields,
            Shape::Context => &self.profile.context_fields,
            Shape::Gap => &self.profile.gap_fields,
            Shape::Label => &self.profile.label_fields,
        }
        .iter()
        .filter(|f| f.path.is_none())
        .filter_map(|f| {
            let part = serde_json::to_value(f.part).ok()?;
            Some((part.as_str()?.to_owned(), f.name.as_str()))
        })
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
        .chain(&profile.gap_fields)
        .chain(&profile.model_fields)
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

/// The kind a metrics profile's datatype key (a value kind, or `time`) is written as: JSON as
/// text, bytes as bytes when raw and as text under hex or base64. Refused bytes and an unknown key
/// name no datatype.
fn written_kind(key: &str, rules: &ValueRules) -> Result<&'static str, Error> {
    match key {
        "time" => Ok("time"),
        "json" => Ok("text"),
        "bytes" => match rules.bytes {
            BytesRule::Raw => Ok("bytes"),
            BytesRule::Base64 | BytesRule::Hex => Ok("text"),
            BytesRule::Refuse => Err(Error::Document("refused bytes name no metric datatype")),
        },
        key => KIND_NAMES
            .iter()
            .copied()
            .find(|k| *k == key)
            .ok_or(Error::Document(
                "a metric datatype key is not a value kind or time",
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

/// A metrics field's role: as declared, else the value is a metric and the rest properties.
fn metric_role(f: &FieldRule) -> Role {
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
    log_name: String,
    log: String,
    position: u64,
    hash: String,
    format: String,
    contract: String,
}

impl Audit {
    fn of(record: &OutputRecord, profile: &Compiled) -> Self {
        Self {
            log_name: record.log_name.clone(),
            log: record.log.clone(),
            position: record.position,
            hash: record.hash.clone(),
            format: profile.cite(),
            contract: format!("{}@{}", record.contract.name, record.contract.version),
        }
    }

    /// The log's genesis identity (which log of its name).
    pub fn log_genesis(&self) -> &str {
        &self.log
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    /// The audit set as (header name, value) pairs, in a fixed order: `kyubi-log` is the log's
    /// name (`<site>/<log>`, what consumers key on), `kyubi-log-genesis` its genesis identity
    /// (which log of that name: a re-created log has a new one), then the record's position and
    /// hash, the format and the contract.
    pub fn headers(&self) -> [(&'static str, String); 6] {
        [
            ("kyubi-log", self.log_name.clone()),
            ("kyubi-log-genesis", self.log.clone()),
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
    /// A cell the target's wire grammar cannot carry (a line protocol tag holding a line
    /// break): the record is refused, never rewritten.
    #[error("the target's wire cannot carry {0}")]
    Wire(&'static str),
}

/// A part of a record written as no value (a non-finite float, a quality the format has no code
/// for): recorded beside the record so the output reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loss {
    pub field: String,
    pub reason: &'static str,
}

/// One part an address is built from: transport addressing data. A part of the record, or one
/// of the transport's own settings (a configured topic), bound once when the output opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AddressPart {
    Record {
        part: Part,
        /// For `part = "context"`: the path from the profile's context root.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// One of the transport's settings, by name ([`Addressing::bind`] gives its value).
    Setting { setting: String },
    /// A fixed part of the transport's own addressing data (a topic's first levels), written
    /// under the escape rule when the addressing is bound.
    Fixed { fixed: String },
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
/// transport's own data; the CLR computes the values, so the transport never reads the record,
/// and applies the transport's rules as data, so it names no transport. Checked when it loads: a
/// transport that takes a fixed number of parts says so (`parts`), and any other number is
/// refused there, not at the first record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "AddressingData")]
pub struct Addressing {
    /// The message key (a broker's key, an ordering key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<AddressPart>,
    /// The topic or path parts, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topic: Vec<AddressPart>,
    /// How many topic or path parts the transport takes (its own fact); none: any number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
    /// A context set is sent as one message per thing of this type (and the rows that refer to
    /// it, [`OutputRecord::each`]), addressed by [`Part::Thing`]: a transport that keeps one
    /// message per address (a retained topic per asset). None: one message per set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub each: Option<String>,
    /// How each topic or path part is written in this transport's syntax.
    pub escape: Escape,
}

/// The number of topic or path parts a transport takes, as data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parts {
    pub min: usize,
    pub max: usize,
}

/// [`Addressing`] as written, before it is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddressingData {
    #[serde(default)]
    key: Option<AddressPart>,
    #[serde(default)]
    topic: Vec<AddressPart>,
    #[serde(default)]
    parts: Option<Parts>,
    #[serde(default)]
    each: Option<String>,
    escape: Escape,
}

impl TryFrom<AddressingData> for Addressing {
    type Error = String;
    fn try_from(d: AddressingData) -> Result<Self, String> {
        let addressing = Self {
            key: d.key,
            topic: d.topic,
            parts: d.parts,
            each: d.each,
            escape: d.escape,
        };
        if addressing.each.as_deref().is_some_and(str::is_empty) {
            return Err("a context set sent per thing names the thing's type".into());
        }
        addressing.check().map_err(|e| e.to_string())?;
        Ok(addressing)
    }
}

impl Addressing {
    /// The shape rules of an addressing (also applied to one built in code, when it encodes).
    fn check(&self) -> Result<(), Refused> {
        if let Some(parts) = self.parts
            && !(parts.min..=parts.max).contains(&self.topic.len())
        {
            return Err(Refused::Escape(
                "the addressing names a number of parts its transport does not take",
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
            AddressPart::Fixed { fixed } => Ok(AddressPart::Bound(if escaped {
                self.escape.apply(fixed)?
            } else {
                fixed.clone()
            })),
            other => Ok(other.clone()),
        };
        Ok(Self {
            key: self.key.as_ref().map(|k| bind(k, false)).transpose()?,
            topic: self
                .topic
                .iter()
                .map(|t| bind(t, true))
                .collect::<Result<_, _>>()?,
            parts: self.parts,
            each: self.each.clone(),
            escape: self.escape.clone(),
        })
    }
}

/// What a transport does with a byte its parts cannot hold as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outside {
    /// Written as `%` and two upper-case hex digits, so the part reads back exactly.
    Percent,
    /// Refused: the transport has no escape.
    Refuse,
    /// Kept as it is: the transport's parts hold any text but the characters `refuse_chars`
    /// names (a topic level written as it always was).
    Keep,
}

/// How a transport writes one topic or path part so it stays one part: the transport's own rule,
/// as data (the bytes it keeps, what becomes of any other, the values it cannot hold and its
/// longest part); the CLR applies it and knows no transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "EscapeData", into = "EscapeData")]
pub struct Escape {
    data: EscapeData,
    kept: [bool; 128],
}

/// [`Escape`] as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EscapeData {
    /// The ASCII bytes a part keeps as they are: characters and `a-z` style ranges.
    pub keep: String,
    /// What becomes of any other byte.
    pub other: Outside,
    /// Values a part can never be, as written (`""`, `"."`, `".."`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refuse: Vec<String>,
    /// The longest part in bytes, as written; none: no bound of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
    /// ASCII characters a part can never hold, refused whatever `other` says (a broker's
    /// wildcards and NUL).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refuse_chars: String,
}

impl TryFrom<EscapeData> for Escape {
    type Error = String;
    fn try_from(data: EscapeData) -> Result<Self, String> {
        let mut kept = [false; 128];
        let spec = data.keep.as_bytes();
        let mut i = 0;
        while let Some(&b) = spec.get(i) {
            let (from, to, step) = match (spec.get(i + 1), spec.get(i + 2)) {
                (Some(b'-'), Some(&to)) => (b, to, 3),
                _ => (b, b, 1),
            };
            if !from.is_ascii() || !to.is_ascii() || from > to {
                return Err("an escape keeps ASCII characters and ranges only".into());
            }
            for c in from..=to {
                kept[usize::from(c)] = true;
            }
            i += step;
        }
        if data.max_bytes == Some(0) {
            return Err("an escape's longest part is at least one byte".into());
        }
        if !data.refuse_chars.is_ascii() {
            return Err("an escape refuses ASCII characters only".into());
        }
        if data.refuse_chars.bytes().any(|b| kept[usize::from(b)]) {
            return Err("an escape cannot keep a character it refuses".into());
        }
        Ok(Self { data, kept })
    }
}

impl From<Escape> for EscapeData {
    fn from(e: Escape) -> Self {
        e.data
    }
}

impl Escape {
    /// The rule `data` describes.
    ///
    /// # Errors
    /// It keeps a byte that is not ASCII, names a range backwards, or bounds a part at zero.
    pub fn new(data: EscapeData) -> Result<Self, String> {
        Self::try_from(data)
    }

    /// `value` as one part under this rule.
    ///
    /// # Errors
    /// The rule cannot represent `value` ([`Refused::Escape`]).
    pub fn apply(&self, value: &str) -> Result<String, Refused> {
        if self.data.refuse.iter().any(|r| r == value) {
            return Err(Refused::Escape("a value this transport's parts cannot be"));
        }
        let mut out = String::with_capacity(value.len());
        for c in value.chars() {
            let kept = u8::try_from(c)
                .ok()
                .and_then(|b| self.kept.get(usize::from(b)).copied())
                .unwrap_or(false);
            if kept {
                out.push(c);
            } else if c.is_ascii() && self.data.refuse_chars.contains(c) {
                return Err(Refused::Escape(
                    "a character this transport's parts can never hold",
                ));
            } else {
                match self.data.other {
                    Outside::Percent => {
                        let mut buf = [0u8; 4];
                        for byte in c.encode_utf8(&mut buf).bytes() {
                            out.push_str(&format!("%{byte:02X}"));
                        }
                    }
                    Outside::Keep => out.push(c),
                    Outside::Refuse => {
                        return Err(Refused::Escape(
                            "a character this transport's parts cannot hold",
                        ));
                    }
                }
            }
        }
        if self.data.max_bytes.is_some_and(|max| out.len() > max) {
            return Err(Refused::Escape("a part over this transport's bound"));
        }
        Ok(out)
    }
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
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    /// Unsigned 64-bit, exact through u64::MAX.
    U64(u64),
    /// Single-precision float.
    F32(f32),
    /// Double-precision float.
    F64(f64),
    Text(String),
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

    /// The cell as plain text (addressing values, a line protocol tag).
    pub(crate) fn text(&self) -> Option<String> {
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
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The column's declared type (fixed by the profile, the same for every record).
    pub fn column_type(&self) -> ColumnType {
        self.column_type
    }
    pub fn role(&self) -> Role {
        self.role
    }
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

/// A property of a metric: name, datatype name, value.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    name: String,
    datatype: String,
    value: Cell,
}

impl Property {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn datatype(&self) -> &str {
        &self.datatype
    }
    pub fn value(&self) -> &Cell {
        &self.value
    }
}

/// One metric: name, datatype name, typed value, source time, alias and properties.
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
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The codec's datatype name (the session maps it to its code). `None` only for a value metric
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
    pub fn properties(&self) -> &[Property] {
        &self.properties
    }
}

/// Metrics plus the audit set: only [`encode_metrics`] builds one.
#[derive(Debug, Clone)]
pub struct MetricList {
    metrics: Vec<Metric>,
    audit: Audit,
    losses: Vec<Loss>,
}

impl MetricList {
    pub fn metrics(&self) -> &[Metric] {
        &self.metrics
    }
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
    /// What of the record was written as no value, and why.
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }
    /// The same metrics carrying the aliases the transport's session announced in its birth (the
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
    let gap = record.gap.as_ref();
    let measure = record.measure.as_ref();
    let labelled = record.labelled.as_ref();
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
        Part::Thing => text(&record.thing),
        Part::Contract => Cell::Text(record.contract.name.clone()),
        Part::ContractVersion => Cell::U64(record.contract.version),
        Part::GapCause => gap.map_or(Cell::Null(C::U8), |g| Cell::U8(g.cause.code())),
        Part::GapFrom => gap.map_or(Cell::Null(C::TimeMs), |g| Cell::TimeMs(g.last_seen.get())),
        Part::GapDetected => {
            gap.map_or(Cell::Null(C::TimeMs), |g| Cell::TimeMs(g.detected_at.get()))
        }
        Part::GapLost => gap
            .and_then(|g| g.lost)
            .map_or(Cell::Null(C::U64), |l| Cell::U64(l.values)),
        // A channel without a measure has none: no value, never a loss.
        Part::Measure => measure.map_or(Cell::Null(C::U32), |m| Cell::U32(m.label.concept.get())),
        Part::MeasureLabel => {
            measure.map_or(Cell::Null(C::Text), |m| Cell::Text(m.label.text.clone()))
        }
        Part::MeasureLabelSource => measure.map_or(Cell::Null(C::Text), |m| Cell::Text(m.source())),
        Part::MeasureLanguage => measure.map_or(Cell::Null(C::Text), |m| Cell::Text(m.key().1)),
        Part::LabelSince => measure.map_or(Cell::Null(C::TimeMs), |m| Cell::TimeMs(m.since_ms)),
        Part::LabelSequence => labelled.map_or(Cell::Null(C::U64), |(n, _)| Cell::U64(*n)),
        Part::LabelsVersion => labelled.map_or(Cell::Null(C::Text), |(_, v)| Cell::Text(v.clone())),
        // Written only by the model encoder, from its own fields.
        Part::ModelLog
        | Part::ModelId
        | Part::ModelVersion
        | Part::ModelEdition
        | Part::ModelValidFrom
        | Part::ModelValidTo
        | Part::ModelSignature => return Err(Refused::Kind("model")),
    })
}

/// The shape and fields a record is written with: a reading's, a context record's or a gap's
/// (a profile without fields for that shape writes none of it); any other record is not written
/// by any field, never written as nulls ([`Compiled::disposition`] says whether it is declared
/// not sent or refused).
fn fields_of<'a>(
    record: &OutputRecord,
    profile: &'a Compiled,
) -> Result<(Shape, &'a [Node], &'a [FieldRule]), Refused> {
    let p = &profile.profile;
    match record.shape {
        None => Err(Refused::Kind("record")),
        Some(Shape::Context) if p.context_fields.is_empty() => Err(Refused::Kind("context")),
        Some(Shape::Gap) if p.gap_fields.is_empty() => Err(Refused::Kind("gap")),
        Some(Shape::Reading) if p.fields.is_empty() => Err(Refused::Kind("reading")),
        Some(Shape::Context) => Ok((Shape::Context, &profile.context_tree, &p.context_fields)),
        Some(Shape::Gap) => Ok((Shape::Gap, &profile.gap_tree, &p.gap_fields)),
        Some(Shape::Reading) => Ok((Shape::Reading, &profile.tree, &p.fields)),
        // Never a record's own shape: a label row is written beside its reading.
        Some(Shape::Label) => Err(Refused::Kind("label")),
    }
}

/// What a profile does with one record: writes it, declares it not sent (why, in the
/// profile's words, which the screens show), or refuses it (a recorded loss the host sets
/// aside). Nothing is confirmed without either a message or a declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition<'a> {
    /// A field set writes it.
    Written,
    /// The profile declares this kind not sent.
    NotSent(&'a str),
    /// No field writes it and the profile does not declare it: refused, with why.
    Refused(String),
}

impl Compiled {
    /// What this profile does with `record` (see [`Disposition`]).
    pub fn disposition(&self, record: &OutputRecord) -> Disposition<'_> {
        if fields_of(record, self).is_ok() {
            return Disposition::Written;
        }
        let kind = record.kind_name();
        match kind.and_then(|k| self.profile.not_sent.get(k)) {
            Some(why) => Disposition::NotSent(why),
            None => Disposition::Refused(format!(
                "format {} writes no {} record and does not declare it not sent",
                self.cite(),
                kind.map_or_else(|| format!("kind {}", record.kind), str::to_owned)
            )),
        }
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
        AddressPart::Setting { .. } | AddressPart::Fixed { .. } => {
            return Err(Refused::Address("unbound setting"));
        }
    };
    let field = FieldRule {
        name: String::new(),
        part,
        path,
        column_type: None,
        role: None,
        kinds: None,
        max_bytes: None,
        key: false,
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
    addressed_message(record, profile, addressing, bytes, losses)
}

/// `bytes` (one JSON message written for `record`) addressed by the transport's `addressing`,
/// held to the profile's bound with its key and topic.
fn addressed_message(
    record: &OutputRecord,
    profile: &Compiled,
    addressing: &Addressing,
    bytes: Vec<u8>,
    losses: Vec<Loss>,
) -> Result<EncodedMessage, Refused> {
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
    row_of(record, profile, shape, fields)
}

/// The label row written beside `record`: its measure's label under the number the target
/// takes next, when this is the first reading of that label the target does not hold yet (none
/// otherwise, and none for a profile with no labels table).
///
/// # Errors
/// The profile is not a `row` profile, or the row is over its bound.
pub fn encode_label_row(
    record: &OutputRecord,
    profile: &Compiled,
) -> Result<Option<TypedRow>, Refused> {
    if profile.profile.family != Family::Row {
        return Err(Refused::Family(profile.profile.family));
    }
    if record.labelled.is_none() || profile.profile.label_fields.is_empty() {
        return Ok(None);
    }
    row_of(record, profile, Shape::Label, &profile.profile.label_fields).map(Some)
}

/// `record` as the cells of `fields`, a row of `shape`'s table.
fn row_of(
    record: &OutputRecord,
    profile: &Compiled,
    shape: Shape,
    fields: &[FieldRule],
) -> Result<TypedRow, Refused> {
    let tables = profile
        .profile
        .tables
        .as_ref()
        .ok_or(Refused::Family(Family::Row))?;
    let table = match shape {
        Shape::Reading => tables.readings.clone(),
        Shape::Context => tables.context.clone().ok_or(Refused::Kind("context"))?,
        Shape::Gap => tables.gaps.clone().ok_or(Refused::Kind("gap"))?,
        Shape::Label => tables.labels.clone().ok_or(Refused::Kind("label"))?,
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

fn metric_datatype(
    cell: &Cell,
    kind: Option<&'static str>,
    sp: &MetricRules,
) -> Result<String, Refused> {
    let name = kind.unwrap_or_else(|| column_kind(cell.type_of()));
    sp.datatypes.get(name).cloned().ok_or(Refused::Kind(name))
}

/// The kind name a cell of type `t` is written as (`time` for a time, never `json`).
fn column_kind(t: ColumnType) -> &'static str {
    if t == ColumnType::TimeMs {
        return "time";
    }
    KIND_NAMES
        .iter()
        .copied()
        .find(|k| kind_type(k) == t && *k != "json")
        .unwrap_or("text")
}

/// The record as metrics, under a `metrics` profile: the metric fields become
/// metrics (with the reading's source time), the property fields properties of the value metric,
/// and the value metric carries the Int32 quality property from the profile's quality language.
///
/// # Errors
/// The profile is not a `metrics` profile, has no datatype for a kind it writes, refuses a
/// kind, or the metrics are over their bound.
pub fn encode_metrics(record: &OutputRecord, profile: &Compiled) -> Result<MetricList, Refused> {
    let (Family::Metrics, Some(sp), Some(quality)) = (
        profile.profile.family,
        profile.profile.metrics.as_ref(),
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
        if metric_role(f) == Role::Property {
            // Never the value (refused at load): a part of its own natural type.
            properties.push(Property {
                name: f.name.clone(),
                datatype: metric_datatype(&value, None, sp)?,
                value,
            });
            continue;
        }
        let datatype = match (f.part, record.value.as_ref()) {
            // No value: a null metric under the datatype its birth announced (the session's).
            (Part::Value, None) => None,
            (Part::Value, Some(v)) => Some(metric_datatype(&value, Some(kind_name(v)), sp)?),
            _ => Some(metric_datatype(&value, None, sp)?),
        };
        let mut own = Vec::new();
        if f.part == Part::Value
            && let Some(q) = record.quality.or(sp.absent_quality)
        {
            match quality.codes.get(&q) {
                Some(code) => own.push(Property {
                    name: quality.property.clone(),
                    datatype: sp.int32.clone(),
                    value: Cell::I32(*code),
                }),
                None => l.add("the quality class has no code in the metric language"),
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

    #[test]
    fn a_column_types_name_is_its_serde_name() {
        for t in [
            ColumnType::Bool,
            ColumnType::I8,
            ColumnType::I16,
            ColumnType::I32,
            ColumnType::I64,
            ColumnType::U8,
            ColumnType::U16,
            ColumnType::U32,
            ColumnType::U64,
            ColumnType::F32,
            ColumnType::F64,
            ColumnType::Text,
            ColumnType::Bytes,
            ColumnType::TimeMs,
        ] {
            assert_eq!(serde_json::to_value(t).unwrap(), t.name());
        }
    }

    /// A value metric whose record carries no value goes out null under the datatype its birth
    /// announced (the session's), never under a guessed one.
    #[test]
    fn a_value_metric_without_a_value_is_null_and_takes_its_birth_datatype() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // The shipped settings and context model, the Sparkplug language and codec injected as
        // the output's composition root does.
        let language =
            std::fs::read_to_string(root.join("context/languages/sparkplug-b.json")).unwrap();
        let formats = crate::writer::shipped_formats()
            .unwrap()
            .with_language("sparkplug-b", &language)
            .with_metric_datatypes(
                kyubi_sparkplug::DataType::value_kinds(),
                kyubi_sparkplug::DataType::property_kinds(),
            )
            .with_metric_codes(kyubi_sparkplug::DataType::codes());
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
