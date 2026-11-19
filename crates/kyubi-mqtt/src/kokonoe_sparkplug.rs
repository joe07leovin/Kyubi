//! Kokonoe's Sparkplug B face (ADR 0018, M6 step 7): the model and the state
//! of one edge node. Broker-agnostic, no I/O, no protobuf type: the MQTT
//! adapter encodes [`Payload`] with `prost`.
//!
//! - One edge node: `group` and `edge_node` come from config.
//! - Device = the pack-resolved owning entity, folded with the step 2
//!   escaper; metric = the signal. Unmapped channels are not published.
//! - [`SparkplugFace::birth`] restarts `seq` at 0: NBIRTH (with `bdSeq`),
//!   then one DBIRTH per device with every metric's current value.
//! - [`SparkplugFace::data`] makes one DDATA per value or gap, `seq` 0-255
//!   wrapping. A gap is `is_null` with `quality` bad, never the last value.
//! - Forward-only ([`replaces_latest`]) decides what is current. A record
//!   that does not become current (a late value that is older, a backfill or
//!   operator value, or a replay of a record the face already saw) is
//!   `is_historical`.
//! - Nothing is retained, and no command topic exists (ADR 0012).

use std::collections::BTreeMap;

use crate::kokonoe_payload::{
    Latest, MappingVersion, Origin, cause_name, is_valid_json, replaces_latest, worst,
};
use crate::kokonoe_topic::PointPath;
use kyubi_context::mapping::UnitOfMeasure;
use kyubi_context::mapping_suggest::suggest_segment;
use kyubi_core::ChannelId;
use kyubi_core::Envelope;
use kyubi_core::PayloadEncoding;
use kyubi_core::Record;
use kyubi_core::SeqId;
use kyubi_core::TimestampMs;
use kyubi_core::{LateDelivery, QualityClass, RawReading};
use kyubi_core::{LogId, RecordRef};

use crate::kokonoe_template::{Engineering, Instance, Model, TemplateError, TemplateLayout};
use kyubi_core::context_rows::Snapshot;

/// The Sparkplug B topic namespace.
pub const NAMESPACE: &str = "spBv1.0";

/// The NBIRTH/NDEATH metric that carries the birth-death sequence.
pub const BD_SEQ_METRIC: &str = "bdSeq";
/// How many `seq` (and `bdSeq`) values there are: 0-255, then 0 again.
pub const SEQ_VALUES: u64 = 256;

/// The NBIRTH metric the spec requires for host rebirth requests. It is
/// born `false`; NCMD is never subscribed (ADR 0012).
pub const REBIRTH_METRIC: &str = "Node Control/Rebirth";

/// A rejected Sparkplug id or map.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SparkplugError {
    /// A group or edge node id that is empty or holds `/`, `+` or `#`.
    #[error("invalid Sparkplug id {value:?}: non-empty, no '/', '+' or '#'")]
    InvalidId {
        /// The rejected id.
        value: String,
    },
    /// An equipment path with nothing left once folded.
    #[error("equipment path {path:?} folds to nothing")]
    Unfoldable {
        /// The path.
        path: String,
    },
    /// Two channels on one device and metric.
    #[error("channels {first} and {second} both map to Sparkplug metric {device}/{metric}")]
    Collision {
        /// The shared device.
        device: String,
        /// The shared metric.
        metric: String,
        /// The channel that claimed it first (in `ChannelId` order).
        first: ChannelId,
        /// The channel that collided with it.
        second: ChannelId,
    },
}

/// A group or edge node id from config.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SparkplugId(String);

impl SparkplugId {
    /// Validates an id: non-empty, no `/`, `+` or `#`.
    pub fn new(value: impl Into<String>) -> Result<Self, SparkplugError> {
        let value = value.into();
        if value.is_empty() || value.contains(['/', '+', '#', '\0']) {
            return Err(SparkplugError::InvalidId { value });
        }
        Ok(Self(value))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The birth-death sequence of one connection, 0-255, wrapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct BdSeq(u8);

impl BdSeq {
    /// Wraps a value.
    pub const fn new(value: u8) -> Self {
        Self(value)
    }

    /// The value.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The next one, wrapping 255 to 0.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// One channel to publish on Sparkplug.
#[derive(Debug, Clone)]
pub struct SparkplugPoint {
    /// The channel.
    pub channel: ChannelId,
    /// Its point; an unmapped one is skipped.
    pub point: PointPath,
    /// How its payload is encoded; gives the metric's datatype.
    pub encoding: PayloadEncoding,
    /// Its unit of measure, if mapped.
    pub unit: Option<UnitOfMeasure>,
}

/// One metric of the edge node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricDef {
    device: String,
    name: String,
    alias: u64,
    encoding: PayloadEncoding,
    unit: Option<String>,
}

impl MetricDef {
    /// The device id.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The metric name (the signal).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The alias, from 1.
    pub fn alias(&self) -> u64 {
        self.alias
    }

    /// How its payload is encoded.
    pub fn encoding(&self) -> PayloadEncoding {
        self.encoding
    }
}

/// Each mapped channel's device, metric and alias under one edge node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkplugMap {
    group: SparkplugId,
    node: SparkplugId,
    metrics: BTreeMap<ChannelId, MetricDef>,
}

impl SparkplugMap {
    /// Builds the map. Unmapped points are skipped. Aliases are 1.. in
    /// (device, metric) order. Fails on two channels with one device and
    /// metric (checked in `ChannelId` order).
    pub fn build(
        group: SparkplugId,
        node: SparkplugId,
        points: impl IntoIterator<Item = SparkplugPoint>,
    ) -> Result<Self, SparkplugError> {
        let mut by_channel = BTreeMap::new();
        for p in points {
            let PointPath::Mapped(path) = &p.point else {
                continue;
            };
            let owner = path.owner.as_ref().ok_or(SparkplugError::Unfoldable {
                path: path.topic.clone(),
            })?;
            let device = suggest_segment(owner).ok_or_else(|| SparkplugError::Unfoldable {
                path: owner.clone(),
            })?;
            by_channel.insert(
                p.channel,
                (
                    device,
                    path.name
                        .clone()
                        .ok_or_else(|| SparkplugError::Unfoldable {
                            path: path.topic.clone(),
                        })?,
                    p.encoding,
                    p.unit.map(|u| u.as_str().to_owned()),
                ),
            );
        }
        let mut seen: BTreeMap<(String, String), ChannelId> = BTreeMap::new();
        for (channel, (device, metric, _, _)) in &by_channel {
            let key = (device.clone(), metric.clone());
            if let Some(first) = seen.get(&key) {
                return Err(SparkplugError::Collision {
                    device: key.0,
                    metric: key.1,
                    first: *first,
                    second: *channel,
                });
            }
            seen.insert(key, *channel);
        }
        let aliases: BTreeMap<ChannelId, u64> =
            seen.values().zip(1u64..).map(|(c, a)| (*c, a)).collect();
        let metrics = by_channel
            .into_iter()
            .map(|(channel, (device, name, encoding, unit))| {
                let alias = aliases.get(&channel).copied().unwrap_or_default();
                (
                    channel,
                    MetricDef {
                        device,
                        name,
                        alias,
                        encoding,
                        unit,
                    },
                )
            })
            .collect();
        Ok(Self {
            group,
            node,
            metrics,
        })
    }

    /// The channel's metric, if it publishes.
    pub fn metric(&self, channel: &ChannelId) -> Option<&MetricDef> {
        self.metrics.get(channel)
    }

    /// Every metric, in alias order.
    pub fn metrics(&self) -> Vec<(ChannelId, &MetricDef)> {
        let mut all: Vec<_> = self.metrics.iter().map(|(c, d)| (*c, d)).collect();
        all.sort_by_key(|(_, d)| d.alias);
        all
    }

    /// The topic of a message: `spBv1.0/<group>/<type>/<edge_node>[/<device>]`.
    pub fn topic(&self, kind: MessageType, device: Option<&str>) -> String {
        topic(self.group.as_str(), kind, self.node.as_str(), device)
    }
}

/// The topic of a message: `spBv1.0/<group>/<type>/<edge_node>[/<device>]`; one
/// spelling for every MQTT role.
pub fn topic(group: &str, kind: MessageType, node: &str, device: Option<&str>) -> String {
    let base = format!("{NAMESPACE}/{group}/{}/{node}", kind.as_str());
    match device {
        Some(d) => format!("{base}/{d}"),
        None => base,
    }
}

/// A Sparkplug message type (the topic's third level).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageType {
    /// Edge node birth.
    NBirth,
    /// Edge node death (the will).
    NDeath,
    /// Edge node data.
    NData,
    /// Device birth.
    DBirth,
    /// Device death.
    DDeath,
    /// Device data.
    DData,
    /// Node command (a host's rebirth request).
    NCmd,
    /// Device command.
    DCmd,
}

impl MessageType {
    /// Every message type, node types first.
    pub const ALL: [Self; 8] = [
        Self::NBirth,
        Self::NDeath,
        Self::NData,
        Self::NCmd,
        Self::DBirth,
        Self::DDeath,
        Self::DData,
        Self::DCmd,
    ];

    /// The topic level.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NBirth => "NBIRTH",
            Self::NDeath => "NDEATH",
            Self::NData => "NDATA",
            Self::DBirth => "DBIRTH",
            Self::DDeath => "DDEATH",
            Self::DData => "DDATA",
            Self::NCmd => "NCMD",
            Self::DCmd => "DCMD",
        }
    }

    /// The message type a topic level names.
    pub fn parse(level: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == level)
    }

    /// The type addresses a device (`/<device>` follows the edge node).
    pub const fn is_device(self) -> bool {
        matches!(self, Self::DBirth | Self::DDeath | Self::DData | Self::DCmd)
    }
}

/// Sparkplug B scalar and template datatypes (codes and names from
/// `sparkplug_b.proto`): one table for every MQTT role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum DataType {
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    Float,
    Double,
    Boolean,
    String,
    DateTime,
    Text,
    Uuid,
    Bytes,
    File,
    Template,
}

impl DataType {
    /// The proto `DataType` code.
    pub const fn code(self) -> u32 {
        match self {
            Self::Int8 => 1,
            Self::Int16 => 2,
            Self::Int32 => 3,
            Self::Int64 => 4,
            Self::UInt8 => 5,
            Self::UInt16 => 6,
            Self::UInt32 => 7,
            Self::UInt64 => 8,
            Self::Float => 9,
            Self::Double => 10,
            Self::Boolean => 11,
            Self::String => 12,
            Self::DateTime => 13,
            Self::Text => 14,
            Self::Uuid => 15,
            Self::Bytes => 17,
            Self::File => 18,
            Self::Template => 19,
        }
    }

    /// Every datatype in this table, in code order.
    pub const ALL: [Self; 18] = [
        Self::Int8,
        Self::Int16,
        Self::Int32,
        Self::Int64,
        Self::UInt8,
        Self::UInt16,
        Self::UInt32,
        Self::UInt64,
        Self::Float,
        Self::Double,
        Self::Boolean,
        Self::String,
        Self::DateTime,
        Self::Text,
        Self::Uuid,
        Self::Bytes,
        Self::File,
        Self::Template,
    ];

    /// The datatype a proto code names, if it is in this table.
    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.code() == code)
    }

    /// The specification's name for the datatype.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8",
            Self::Int16 => "Int16",
            Self::Int32 => "Int32",
            Self::Int64 => "Int64",
            Self::UInt8 => "UInt8",
            Self::UInt16 => "UInt16",
            Self::UInt32 => "UInt32",
            Self::UInt64 => "UInt64",
            Self::Float => "Float",
            Self::Double => "Double",
            Self::Boolean => "Boolean",
            Self::String => "String",
            Self::DateTime => "DateTime",
            Self::Text => "Text",
            Self::Uuid => "UUID",
            Self::Bytes => "Bytes",
            Self::File => "File",
            Self::Template => "Template",
        }
    }

    pub(crate) fn of(encoding: PayloadEncoding) -> Self {
        use PayloadEncoding as E;
        match encoding {
            E::F32Be => Self::Float,
            E::F64Be => Self::Double,
            E::I8 => Self::Int8,
            E::U8 => Self::UInt8,
            E::I16Be => Self::Int16,
            E::U16Be => Self::UInt16,
            E::I32Be => Self::Int32,
            E::U32Be => Self::UInt32,
            E::I64Be => Self::Int64,
            E::U64Be => Self::UInt64,
            E::Bool => Self::Boolean,
            E::Utf8 | E::Json => Self::String,
            E::Bytes => Self::Bytes,
        }
    }
}

/// A metric value (the proto `Metric.value` oneof).
#[derive(Debug, Clone, PartialEq)]
pub enum MetricValue {
    /// `int_value`: unsigned up to 32 bits, signed as two's complement.
    Int(u32),
    /// `long_value`: 64-bit, signed as two's complement.
    Long(u64),
    /// `float_value`.
    Float(f32),
    /// `double_value`.
    Double(f64),
    /// `boolean_value`.
    Boolean(bool),
    /// `string_value`.
    String(String),
    /// `bytes_value`.
    Bytes(Vec<u8>),
    /// `template_value`: a definition (NBIRTH) or an instance (DBIRTH, DDATA).
    Template(TemplateValue),
}

/// A Sparkplug Template: a definition or an instance of one.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateValue {
    /// The definition's version.
    pub version: Option<String>,
    /// An instance's definition name; `None` on a definition.
    pub template_ref: Option<String>,
    /// A definition (NBIRTH) rather than an instance.
    pub is_definition: bool,
    /// The members.
    pub metrics: Vec<Metric>,
}

/// A metric property value; `None` is published `is_null`.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    /// Type UInt32.
    UInt32(Option<u32>),
    /// Type UInt64.
    UInt64(Option<u64>),
    /// Type String.
    String(Option<String>),
    /// Type Double.
    Double(Option<f64>),
}

/// One metric property.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    /// The key.
    pub key: String,
    /// The value.
    pub value: PropertyValue,
}

/// One metric.
#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    /// The name (births only).
    pub name: Option<String>,
    /// The alias.
    pub alias: Option<u64>,
    /// The source time, ms since the epoch.
    pub timestamp: Option<u64>,
    /// The datatype.
    pub datatype: DataType,
    /// Not the current value.
    pub is_historical: bool,
    /// The value; `None` is published `is_null`.
    pub value: Option<MetricValue>,
    /// The proof: quality, status, unit, recordRef, seq, ...
    pub properties: Vec<Property>,
}

/// One Sparkplug payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Payload {
    /// When the message was made, ms since the epoch.
    pub timestamp: Option<u64>,
    /// The Sparkplug `seq` (0-255); `None` on NDEATH.
    pub seq: Option<u64>,
    /// The metrics.
    pub metrics: Vec<Metric>,
}

/// A message ready to encode and publish (never retained).
#[derive(Debug, Clone, PartialEq)]
pub struct SparkplugMessage {
    /// The topic.
    pub topic: String,
    /// The payload.
    pub payload: Payload,
}

#[derive(Debug, Clone)]
struct Current {
    latest: Latest,
    metric: Metric,
}

/// Template state: the model the last birth announced and the one waiting
/// for the next (paced) rebirth.
#[derive(Debug, Clone)]
struct Templates {
    layout: TemplateLayout,
    born: Model,
    pending: Option<Model>,
    refused: Option<TemplateError>,
    facts: BTreeMap<ChannelId, Engineering>,
}

/// The state of one edge node: the current value per metric (rebuilt from
/// the log), what it has seen, and the message `seq`.
#[derive(Debug, Clone)]
pub struct SparkplugFace {
    layout: crate::layout::Layout,
    log: LogId,
    map: SparkplugMap,
    mapping_version: Option<MappingVersion>,
    current: BTreeMap<ChannelId, Current>,
    through: Option<SeqId>,
    seq: u8,
    templates: Option<Templates>,
    rebirth: Option<TemplateLayout>,
}

fn millis(t: TimestampMs) -> Option<u64> {
    u64::try_from(t.get()).ok()
}

impl SparkplugFace {
    /// A face of `log` through `map`, named by bundle `mapping_version`.
    pub fn new(log: LogId, map: SparkplugMap, mapping_version: Option<MappingVersion>) -> Self {
        Self {
            layout: crate::layout::Layout::default(),
            log,
            map,
            mapping_version,
            current: BTreeMap::new(),
            through: None,
            seq: 0,
            templates: None,
            rebirth: None,
        }
    }

    /// Publish things as instances of their kind's Template when `layout`
    /// says `templates`; `flat` leaves the face as it was.
    #[must_use]
    pub fn with_templates(mut self, layout: TemplateLayout) -> Self {
        self.rebirth = Some(layout.clone());
        if layout.templates() {
            self.templates = Some(Templates {
                layout,
                born: Model::default(),
                pending: None,
                refused: None,
                facts: BTreeMap::new(),
            });
        }
        self
    }

    /// Each point's engineering facts (unit, range, meaning) from its
    /// mapping; templates publish them as member properties.
    #[must_use]
    pub fn with_engineering(mut self, facts: BTreeMap<ChannelId, Engineering>) -> Self {
        if let Some(t) = self.templates.as_mut() {
            t.facts = facts;
        }
        self
    }

    /// Builds the templates of `snapshot` now (layout time): the first birth
    /// carries them. Without templates on, does nothing.
    ///
    /// # Errors
    /// A name, member count, conflict or birth size the layout refuses.
    pub fn with_context(mut self, snapshot: &Snapshot) -> Result<Self, TemplateError> {
        if let Some(model) = self.model_of(snapshot)?
            && let Some(t) = self.templates.as_mut()
        {
            t.born = model;
        }
        Ok(self)
    }

    /// The pacing of a wanted rebirth: `Some` once a context change gave a
    /// new template model that no birth has announced yet.
    pub fn rebirth_wanted(&self) -> Option<std::time::Duration> {
        let t = self.templates.as_ref()?;
        t.pending
            .as_ref()
            .map(|_| std::time::Duration::from_millis(t.layout.rebirth_pace_ms))
    }

    /// The layout section whose pacing and limits rebirths follow, if given.
    pub fn rebirth_layout(&self) -> Option<&TemplateLayout> {
        self.templates
            .as_ref()
            .map(|t| &t.layout)
            .or(self.rebirth.as_ref())
    }

    /// The model the last birth announced (templates on).
    pub fn templates(&self) -> Option<&Model> {
        self.templates.as_ref().map(|t| &t.born)
    }

    fn model_of(&self, snapshot: &Snapshot) -> Result<Option<Model>, TemplateError> {
        let Some(t) = &self.templates else {
            return Ok(None);
        };
        let model = Model::build(&t.layout, &self.map, snapshot, &t.facts)?;
        let limit = t.layout.max_birth_bytes;
        // The first message is the NBIRTH; the rest are DBIRTHs.
        for (index, msg) in self
            .births(
                Some(&model),
                BdSeq::new(u8::MAX),
                TimestampMs::new(i64::MAX),
            )
            .into_iter()
            .enumerate()
        {
            let bytes = crate::sparkplug_proto::encode(&msg.payload).len()
                + msg.topic.len()
                + crate::kokonoe_template::PUBLISH_OVERHEAD;
            if bytes as u64 > limit {
                let device = msg.topic.rsplit('/').next().unwrap_or_default();
                let (message, kind) = if index == 0 {
                    let largest = model
                        .kinds
                        .iter()
                        .max_by_key(|(_, k)| k.members.len())
                        .map(|(name, _)| name.clone())
                        .unwrap_or_default();
                    (MessageType::NBirth.as_str().to_owned(), largest)
                } else {
                    (
                        format!("{} {device}", MessageType::DBirth.as_str()),
                        model
                            .instances
                            .get(device)
                            .map(|i| i.kind.clone())
                            .unwrap_or_default(),
                    )
                };
                return Err(TemplateError::BirthTooLarge {
                    message,
                    kind,
                    bytes,
                    limit,
                });
            }
        }
        Ok(Some(model))
    }

    /// A sealed context change: a new model waits for the paced rebirth; a
    /// model the layout refuses is logged once and the born one kept.
    fn context(&mut self, snapshot: &Snapshot) {
        let result = self.model_of(snapshot);
        let Some(t) = self.templates.as_mut() else {
            return;
        };
        match result {
            Ok(Some(model)) => {
                t.refused = None;
                t.pending = (model != t.born).then_some(model);
            }
            Ok(None) => {}
            Err(err) => {
                if t.refused.as_ref() != Some(&err) {
                    tracing::warn!(error = %err, "kokonoe sparkplug keeps its announced templates");
                    t.refused = Some(err);
                }
            }
        }
    }

    /// Use the same validated property and quality layout as the publication package.
    pub fn with_layout(mut self, layout: crate::layout::Layout) -> Self {
        self.layout = layout;
        self
    }
    fn identify(&self, metric: &mut Metric, channel: ChannelId) {
        if let Some(key) = self.layout.point_identity_key()
            && !metric.properties.iter().any(|p| p.key == key)
        {
            metric
                .properties
                .push(prop(key, PropertyValue::String(Some(channel.to_string()))));
        }
    }
    /// The map.
    pub fn map(&self) -> &SparkplugMap {
        &self.map
    }

    /// The highest record seen.
    pub fn through(&self) -> Option<SeqId> {
        self.through
    }

    /// Reads a record while rebuilding the current values from the log.
    pub fn rebuild(&mut self, envelope: &Envelope) {
        self.observe(envelope);
    }

    /// The NDEATH for `bd_seq`, to register as the will before connecting.
    pub fn death(&self, bd_seq: BdSeq) -> SparkplugMessage {
        SparkplugMessage {
            topic: self.map.topic(MessageType::NDeath, None),
            payload: Payload {
                timestamp: None,
                seq: None,
                metrics: vec![bd_seq_metric(bd_seq)],
            },
        }
    }

    /// The birth of a connection whose will carries `bd_seq`: `seq` restarts
    /// at 0 with NBIRTH, then one DBIRTH per device (device order) holding
    /// each of its metrics' current value (a metric with no record yet is
    /// `is_null`, quality bad).
    pub fn birth(&mut self, bd_seq: BdSeq, now: TimestampMs) -> Vec<SparkplugMessage> {
        if let Some(t) = self.templates.as_mut()
            && let Some(model) = t.pending.take()
        {
            t.born = model;
        }
        let out = self.births(self.templates.as_ref().map(|t| &t.born), bd_seq, now);
        self.seq = (out.len() % 256) as u8;
        out
    }

    /// NBIRTH and the DBIRTHs under `model` (flat when `None`), `seq` from 0.
    fn births(
        &self,
        model: Option<&Model>,
        bd_seq: BdSeq,
        now: TimestampMs,
    ) -> Vec<SparkplugMessage> {
        let mut seq = 0u8;
        let mut next_seq = || {
            let s = seq;
            seq = seq.wrapping_add(1);
            Some(u64::from(s))
        };
        let timestamp = millis(now);
        let mut node_metrics = vec![
            bd_seq_metric(bd_seq),
            Metric {
                name: Some(REBIRTH_METRIC.to_owned()),
                alias: None,
                timestamp,
                datatype: DataType::Boolean,
                is_historical: false,
                value: Some(MetricValue::Boolean(false)),
                properties: Vec::new(),
            },
        ];
        let templates = self.templates.as_ref().zip(model);
        if let Some((t, model)) = templates {
            node_metrics.extend(model.kinds.iter().map(|(kind, def)| {
                Metric {
                    name: Some(format!("{}{kind}", t.layout.definition_prefix)),
                    alias: None,
                    timestamp,
                    datatype: DataType::Template,
                    is_historical: false,
                    value: Some(MetricValue::Template(TemplateValue {
                        version: Some(def.version.clone()),
                        template_ref: None,
                        is_definition: true,
                        metrics: def
                            .members
                            .iter()
                            .map(|(name, m)| Metric {
                                name: Some(name.clone()),
                                alias: None,
                                timestamp: None,
                                datatype: m.datatype,
                                is_historical: false,
                                value: None,
                                properties: engineering(&t.layout, &m.engineering),
                            })
                            .collect(),
                    })),
                    properties: Vec::new(),
                }
            }));
        }
        let mut out = vec![SparkplugMessage {
            topic: self.map.topic(MessageType::NBirth, None),
            payload: Payload {
                timestamp,
                seq: next_seq(),
                metrics: node_metrics,
            },
        }];
        let mut devices: BTreeMap<String, Vec<Metric>> = BTreeMap::new();
        let mut members: BTreeMap<String, Vec<Metric>> = BTreeMap::new();
        for (channel, def) in self.map.metrics() {
            let mut metric = self
                .current
                .get(&channel)
                .map_or_else(|| self.no_data_metric(def), |c| c.metric.clone());
            metric.is_historical = false;
            self.identify(&mut metric, channel);
            if let Some((t, (_, member))) =
                templates.and_then(|(t, m)| Some((t, m.member(&channel)?)))
            {
                metric.name = Some(member.name.clone());
                metric.alias = None;
                metric
                    .properties
                    .extend(engineering(&t.layout, &member.engineering));
                members.entry(def.device.clone()).or_default().push(metric);
                devices.entry(def.device.clone()).or_default();
            } else {
                metric.name = Some(def.name.clone());
                metric.alias = Some(def.alias);
                devices.entry(def.device.clone()).or_default().push(metric);
            }
        }
        for (device, flat) in devices {
            let mut metrics = Vec::with_capacity(flat.len() + 1);
            if let Some(model) = model
                && let Some(instance) = model.instances.get(&device)
            {
                metrics.push(instance_metric(
                    model,
                    instance,
                    timestamp,
                    true,
                    false,
                    members.remove(&device).unwrap_or_default(),
                ));
            }
            metrics.extend(flat);
            out.push(SparkplugMessage {
                topic: self.map.topic(MessageType::DBirth, Some(&device)),
                payload: Payload {
                    timestamp,
                    seq: next_seq(),
                    metrics,
                },
            });
        }
        out
    }

    /// The DDATA for `envelope`, or `None` if it is not a value or gap of a
    /// published metric. Call it in log order after [`Self::birth`].
    pub fn data(&mut self, envelope: &Envelope) -> Option<SparkplugMessage> {
        let (channel, mut metric, current, received) = self.observe(envelope)?;
        let def = self.map.metric(&channel)?;
        metric.alias = Some(def.alias);
        metric.is_historical = !current;
        if let Some(model) = self.templates.as_ref().map(|t| &t.born)
            && let Some((instance, member)) = model.member(&channel)
        {
            metric.alias = None;
            metric.name = Some(member.name.clone());
            let timestamp = metric.timestamp;
            metric = instance_metric(model, instance, timestamp, false, !current, vec![metric]);
        }
        let topic = self.map.topic(MessageType::DData, Some(&def.device));
        Some(SparkplugMessage {
            topic,
            payload: Payload {
                timestamp: millis(received),
                seq: Some(self.next_seq()),
                metrics: vec![metric],
            },
        })
    }

    fn next_seq(&mut self) -> u64 {
        let s = self.seq;
        self.seq = self.seq.wrapping_add(1);
        u64::from(s)
    }

    /// Notes the record; returns its channel, metric body, whether it
    /// became current (new to the face, live or forward in time) and its
    /// receive time.
    fn observe(&mut self, envelope: &Envelope) -> Option<(ChannelId, Metric, bool, TimestampMs)> {
        let seq = envelope.id();
        let fresh = self.through.is_none_or(|t| seq > t);
        self.through = self.through.max(Some(seq));
        let record_ref = RecordRef {
            log: self.log.clone(),
            seq,
        };
        let (channel, mut metric, received) = match envelope.record() {
            Record::RawPayload(r) => {
                let def = self.map.metric(&r.channel.id())?;
                (
                    r.channel.id(),
                    self.value_metric(r, def, &record_ref),
                    r.t_wall,
                )
            }
            Record::ContextSnapshot(snapshot) => {
                self.context(snapshot);
                return None;
            }
            Record::DataGap(g) => {
                let def = self.map.metric(&g.channel)?;
                let metric = Metric {
                    name: None,
                    alias: None,
                    timestamp: millis(g.detected_at),
                    datatype: DataType::of(def.encoding),
                    is_historical: false,
                    value: None,
                    properties: self.properties(
                        def,
                        QualityClass::Bad,
                        None,
                        &record_ref,
                        Origin::Live,
                        Some(("gap_cause", cause_name(g.cause).to_owned())),
                    ),
                };
                (g.channel, metric, g.detected_at)
            }
            _ => return None,
        };
        self.identify(&mut metric, channel);
        let latest = Latest::of(envelope.record())?;
        let late = matches!(
            latest,
            Latest::Value {
                origin: Origin::Backfill | Origin::Operator,
                ..
            }
        );
        let becomes =
            fresh && replaces_latest(self.current.get(&channel).map(|c| &c.latest), &latest);
        if becomes {
            self.current.insert(
                channel,
                Current {
                    latest,
                    metric: metric.clone(),
                },
            );
        }
        Some((channel, metric, becomes && !late, received))
    }

    fn value_metric(&self, r: &RawReading, def: &MetricDef, record_ref: &RecordRef) -> Metric {
        let (value, floor) = decode(r.channel.encoding, r.payload.as_bytes());
        let class = r
            .source_quality
            .map_or(QualityClass::Uncertain, |q| q.class);
        let extra = match &r.late {
            Some(LateDelivery::Backfill { gap }) => Some(("gap_record", gap.to_string())),
            _ => None,
        };
        Metric {
            name: None,
            alias: None,
            timestamp: millis(r.t_origin.unwrap_or(r.t_wall)),
            datatype: DataType::of(def.encoding),
            is_historical: false,
            value,
            properties: self.properties(
                def,
                worst(class, floor),
                r.source_quality.and_then(|q| q.native),
                record_ref,
                Origin::of(r),
                extra,
            ),
        }
    }

    fn properties(
        &self,
        def: &MetricDef,
        quality: QualityClass,
        status: Option<u32>,
        record_ref: &RecordRef,
        origin: Origin,
        extra: Option<(&'static str, String)>,
    ) -> Vec<Property> {
        let mut props = vec![
            prop(
                self.layout.key("quality"),
                PropertyValue::String(Some(self.layout.quality.word(quality).to_owned())),
            ),
            prop(
                self.layout.key("status"),
                PropertyValue::UInt64(status.map(u64::from)),
            ),
            prop(
                self.layout.key("unit"),
                PropertyValue::String(def.unit.clone()),
            ),
            prop(
                self.layout.key("record_ref"),
                PropertyValue::String(Some(record_ref.to_string())),
            ),
            prop(
                self.layout.key("seq"),
                PropertyValue::UInt64(Some(record_ref.seq.get())),
            ),
            prop(
                self.layout.key("mapping_version"),
                PropertyValue::UInt32(self.mapping_version.map(MappingVersion::get)),
            ),
            prop(
                self.layout.key("source"),
                PropertyValue::String(Some(origin.as_str().to_owned())),
            ),
        ];
        if let Some((key, value)) = extra {
            props.push(prop(
                self.layout.key(key),
                PropertyValue::String(Some(value)),
            ));
        }
        props
    }

    fn no_data_metric(&self, def: &MetricDef) -> Metric {
        Metric {
            name: None,
            alias: None,
            timestamp: None,
            datatype: DataType::of(def.encoding),
            is_historical: false,
            value: None,
            properties: vec![
                prop(
                    self.layout.key("quality"),
                    PropertyValue::String(Some(self.layout.quality.bad.clone())),
                ),
                prop(
                    self.layout.key("unit"),
                    PropertyValue::String(def.unit.clone()),
                ),
                prop(
                    self.layout.key("mapping_version"),
                    PropertyValue::UInt32(self.mapping_version.map(MappingVersion::get)),
                ),
            ],
        }
    }
}

fn prop(key: impl Into<String>, value: PropertyValue) -> Property {
    Property {
        key: key.into(),
        value,
    }
}

/// The instance metric of `instance` holding `members`; named in a birth,
/// by alias alone in DDATA.
fn instance_metric(
    model: &Model,
    instance: &Instance,
    timestamp: Option<u64>,
    birth: bool,
    is_historical: bool,
    members: Vec<Metric>,
) -> Metric {
    Metric {
        name: birth.then(|| instance.name.clone()),
        alias: Some(instance.alias),
        timestamp,
        datatype: DataType::Template,
        is_historical,
        value: Some(MetricValue::Template(TemplateValue {
            version: model.kinds.get(&instance.kind).map(|k| k.version.clone()),
            template_ref: Some(instance.kind.clone()),
            is_definition: false,
            metrics: members,
        })),
        properties: Vec::new(),
    }
}

/// The engineering properties a member's facts give, each only when known.
fn engineering(layout: &TemplateLayout, facts: &Engineering) -> Vec<Property> {
    let keys = &layout.properties;
    let number = |text: &Option<String>| {
        text.as_deref()
            .and_then(|t| t.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    let unit = match (&facts.unit_name, &facts.unit) {
        (Some(name), Some(code)) if name != code => Some(format!("{name} ({code})")),
        (name, code) => name.clone().or_else(|| code.clone()),
    };
    [
        unit.map(|u| prop(&keys.unit, PropertyValue::String(Some(u)))),
        number(&facts.low).map(|v| prop(&keys.low, PropertyValue::Double(Some(v)))),
        number(&facts.high).map(|v| prop(&keys.high, PropertyValue::Double(Some(v)))),
        facts
            .meaning
            .clone()
            .map(|m| prop(&keys.documentation, PropertyValue::String(Some(m)))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn bd_seq_metric(bd_seq: BdSeq) -> Metric {
    Metric {
        name: Some(BD_SEQ_METRIC.to_owned()),
        alias: None,
        timestamp: None,
        datatype: DataType::Int64,
        is_historical: false,
        value: Some(MetricValue::Long(u64::from(bd_seq.get()))),
        properties: Vec::new(),
    }
}

/// The typed value and the best quality it can have; `None` is `is_null`
/// (the same cases JSON publishes as `null`).
fn decode(encoding: PayloadEncoding, bytes: &[u8]) -> (Option<MetricValue>, QualityClass) {
    use MetricValue as V;
    use PayloadEncoding as E;
    let good = |v| (Some(v), QualityClass::Good);
    let bad = (None, QualityClass::Bad);
    fn fixed<const N: usize>(b: &[u8]) -> Option<[u8; N]> {
        b.try_into().ok()
    }
    match encoding {
        E::F32Be => fixed(bytes)
            .map(f32::from_be_bytes)
            .filter(|v| v.is_finite())
            .map_or(bad, |v| good(V::Float(v))),
        E::F64Be => fixed(bytes)
            .map(f64::from_be_bytes)
            .filter(|v| v.is_finite())
            .map_or(bad, |v| good(V::Double(v))),
        E::I8 => fixed(bytes).map_or(bad, |b| {
            good(V::Int(i32::from(i8::from_be_bytes(b)) as u32))
        }),
        E::U8 => fixed(bytes).map_or(bad, |b| good(V::Int(u32::from(u8::from_be_bytes(b))))),
        E::I16Be => fixed(bytes).map_or(bad, |b| {
            good(V::Int(i32::from(i16::from_be_bytes(b)) as u32))
        }),
        E::U16Be => fixed(bytes).map_or(bad, |b| good(V::Int(u32::from(u16::from_be_bytes(b))))),
        E::I32Be => fixed(bytes).map_or(bad, |b| good(V::Int(i32::from_be_bytes(b) as u32))),
        E::U32Be => fixed(bytes).map_or(bad, |b| good(V::Int(u32::from_be_bytes(b)))),
        E::I64Be => fixed(bytes).map_or(bad, |b| good(V::Long(i64::from_be_bytes(b) as u64))),
        E::U64Be => fixed(bytes).map_or(bad, |b| good(V::Long(u64::from_be_bytes(b)))),
        E::Bool => match bytes {
            [0] => good(V::Boolean(false)),
            [1] => good(V::Boolean(true)),
            _ => bad,
        },
        E::Utf8 => std::str::from_utf8(bytes).map_or(bad, |s| good(V::String(s.to_owned()))),
        E::Json => match std::str::from_utf8(bytes) {
            Ok(text) if is_valid_json(text) => good(V::String(text.trim().to_owned())),
            _ => bad,
        },
        E::Bytes => good(V::Bytes(bytes.to_vec())),
    }
}

#[cfg(test)]
use crate::schema_fixture;

#[cfg(test)]
mod tests {
    use super::*;

    use kyubi_core::Chain;
    use kyubi_core::EdgeId;
    use kyubi_core::Payload as Bytes;
    use kyubi_core::{ChannelAddress, DeviceId, SourceChannel};
    use kyubi_core::{DataGap, GapCause};
    use kyubi_core::{MonoNs, RunId};

    fn log() -> LogId {
        LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
    }

    fn channel(address: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::U8,
        }
    }

    fn path(equipment: &str, signal: &str) -> PointPath {
        let s = |v: &str| v.to_owned();
        PointPath::mapped(schema_fixture::resolved([
            s("gis"),
            s("pbg"),
            s("salts"),
            s("u200"),
            s(equipment),
            s(signal),
        ]))
    }

    fn point(ch: &SourceChannel, p: PointPath) -> SparkplugPoint {
        SparkplugPoint {
            channel: ch.id(),
            point: p,
            encoding: ch.encoding,
            unit: None,
        }
    }

    fn ids() -> (SparkplugId, SparkplugId) {
        (
            SparkplugId::new("gis").unwrap(),
            SparkplugId::new("edge01").unwrap(),
        )
    }

    fn value(ch: &SourceChannel, ms: i64, v: u8, late: Option<LateDelivery>) -> Record {
        Record::RawPayload(RawReading {
            channel: ch.clone(),
            payload: Bytes::from(vec![v]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(ms),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(ms)),
            source_id: None,
            source_quality: None,
            late,
        })
    }

    fn gap(ch: &SourceChannel, ms: i64) -> Record {
        Record::DataGap(DataGap {
            channel: ch.id(),
            cause: GapCause::Silence,
            last_seen: TimestampMs::new(ms - 500),
            detected_at: TimestampMs::new(ms),
        })
    }

    fn sealed(records: Vec<Record>) -> Vec<Envelope> {
        let mut chain = Chain::new(log());
        records
            .into_iter()
            .map(|r| chain.append(r).unwrap())
            .collect()
    }

    fn face(a: &SourceChannel) -> SparkplugFace {
        let (g, n) = ids();
        let map = SparkplugMap::build(g, n, [point(a, path("tk-201", "level"))]).unwrap();
        SparkplugFace::new(log(), map, Some(MappingVersion::new(3)))
    }

    #[test]
    fn ids_reject_separators_and_wildcards() {
        for bad in ["", "a/b", "a+", "#"] {
            assert!(SparkplugId::new(bad).is_err(), "{bad:?}");
        }
        assert!(SparkplugId::new("Edge 01").is_ok());
    }

    #[test]
    fn device_is_the_folded_equipment_path_metric_the_signal_unmapped_skipped() {
        let (a, b) = (channel("a"), channel("b"));
        let (g, n) = ids();
        let unmapped = PointPath::unmapped(&b.device, &b.address).unwrap();
        let map = SparkplugMap::build(
            g,
            n,
            [point(&a, path("tk-201", "level")), point(&b, unmapped)],
        )
        .unwrap();
        let def = map.metric(&a.id()).unwrap();
        assert_eq!(
            (def.device(), def.name(), def.alias()),
            ("gis-pbg-salts-u200-tk-201", "level", 1)
        );
        assert!(map.metric(&b.id()).is_none());
        assert_eq!(
            map.topic(MessageType::DData, Some(def.device())),
            "spBv1.0/gis/DDATA/edge01/gis-pbg-salts-u200-tk-201"
        );
    }

    #[test]
    fn two_channels_on_one_device_metric_are_rejected() {
        let (a, b) = (channel("a"), channel("b"));
        let (g, n) = ids();
        let err = SparkplugMap::build(
            g,
            n,
            [
                point(&a, path("tk-201", "level")),
                point(&b, path("tk-201", "level")),
            ],
        )
        .unwrap_err();
        assert!(matches!(err, SparkplugError::Collision { .. }), "{err:?}");
    }

    #[test]
    fn seq_wraps_after_255_and_birth_restarts_it() {
        let a = channel("a");
        let mut f = face(&a);
        let births = f.birth(BdSeq::new(0), TimestampMs::new(1));
        let seqs: Vec<_> = births.iter().map(|m| m.payload.seq).collect();
        assert_eq!(seqs, [Some(0), Some(1)]);
        let records = (0..300).map(|i| value(&a, 1000 + i, 1, None)).collect();
        let got: Vec<u64> = sealed(records)
            .iter()
            .map(|e| f.data(e).unwrap().payload.seq.unwrap())
            .collect();
        assert_eq!(&got[..3], &[2, 3, 4]);
        assert_eq!(got[253], 255);
        assert_eq!(got[254], 0);
        assert!(got.iter().all(|s| *s <= 255));
        let again = f.birth(BdSeq::new(1), TimestampMs::new(2));
        assert_eq!(again[0].payload.seq, Some(0));
    }

    #[test]
    fn a_gap_is_null_and_bad_never_the_last_value() {
        let a = channel("a");
        let mut f = face(&a);
        let envs = sealed(vec![value(&a, 1000, 7, None), gap(&a, 2000)]);
        f.rebuild(&envs[0]);
        let g = f.data(&envs[1]).unwrap();
        let m = &g.payload.metrics[0];
        assert_eq!(m.value, None);
        assert!(!m.is_historical);
        assert_eq!(
            m.properties[0].value,
            PropertyValue::String(Some("bad".into()))
        );
        // The next birth carries the gap, not 7.
        let birth = f.birth(BdSeq::new(0), TimestampMs::new(3));
        assert_eq!(birth[1].payload.metrics[0].value, None);
    }

    #[test]
    fn backfill_and_replays_are_historical_live_new_is_not() {
        let a = channel("a");
        let mut f = face(&a);
        let gap_ref = RecordRef {
            log: log(),
            seq: SeqId::new(2).unwrap(),
        };
        let envs = sealed(vec![
            value(&a, 1000, 1, None),
            gap(&a, 3000),
            value(&a, 4000, 2, Some(LateDelivery::Backfill { gap: gap_ref })),
            value(&a, 5000, 3, None),
        ]);
        // Rebuilt up to record 3, born, then replayed from position 1.
        for e in &envs[..3] {
            f.rebuild(e);
        }
        let birth = f.birth(BdSeq::new(4), TimestampMs::new(9));
        assert_eq!(birth[1].payload.metrics[0].value, Some(MetricValue::Int(2)));
        let hist: Vec<bool> = envs
            .iter()
            .skip(1)
            .map(|e| f.data(e).unwrap().payload.metrics[0].is_historical)
            .collect();
        assert_eq!(hist, [true, true, false]);
    }

    #[test]
    fn a_fresh_backfill_is_historical_even_when_it_moves_current() {
        let a = channel("a");
        let mut f = face(&a);
        let gap_ref = RecordRef {
            log: log(),
            seq: SeqId::new(1).unwrap(),
        };
        let envs = sealed(vec![
            gap(&a, 1000),
            value(&a, 2000, 5, Some(LateDelivery::Backfill { gap: gap_ref })),
        ]);
        f.data(&envs[0]);
        let m = f.data(&envs[1]).unwrap();
        assert!(m.payload.metrics[0].is_historical);
        let birth = f.birth(BdSeq::new(0), TimestampMs::new(3));
        assert_eq!(birth[1].payload.metrics[0].value, Some(MetricValue::Int(5)));
    }

    #[test]
    fn signed_values_are_twos_complement() {
        assert_eq!(
            decode(PayloadEncoding::I8, &[0xff]).0,
            Some(MetricValue::Int(u32::MAX))
        );
        assert_eq!(
            decode(PayloadEncoding::I64Be, &(-2i64).to_be_bytes()).0,
            Some(MetricValue::Long(u64::MAX - 1))
        );
        assert_eq!(
            decode(PayloadEncoding::F32Be, &f32::NAN.to_be_bytes()),
            (None, QualityClass::Bad)
        );
    }
}
