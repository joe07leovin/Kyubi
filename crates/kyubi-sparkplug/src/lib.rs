//! The Sparkplug B codec: the wire model (payload, metric, property, template
//! value, datatype, message type), its protobuf form ([`proto`]) and the topic
//! namespace ([`topic`]). No I/O, no connection, no context: the MQTT output
//! (Kokonoe's Sparkplug face) and the MQTT source both build on it, and neither
//! knows the other. Built on `prost` (Apache-2.0) and `kyubi-core`.

use kyubi_core::PayloadEncoding;

pub mod proto;
pub mod topic;

/// The Sparkplug B topic namespace.
pub const NAMESPACE: &str = "spBv1.0";

/// The NBIRTH/NDEATH metric that carries the birth-death sequence.
pub const BD_SEQ_METRIC: &str = "bdSeq";

/// The NBIRTH metric the spec requires for host rebirth requests. It is
/// born `false`; NCMD is never subscribed (ADR 0012).
pub const REBIRTH_METRIC: &str = "Node Control/Rebirth";

/// A group, edge node or device id that is empty or holds `/`, `+`, `#` or NUL.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid Sparkplug id {value:?}: non-empty, no '/', '+' or '#'")]
pub struct IdError {
    /// The rejected id.
    pub value: String,
}

/// A group or edge node id from config.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SparkplugId(String);

impl SparkplugId {
    /// Validates an id: non-empty, no `/`, `+` or `#`.
    pub fn new(value: impl Into<String>) -> Result<Self, IdError> {
        let value = value.into();
        if value.is_empty() || value.contains(['/', '+', '#', '\0']) {
            return Err(IdError { value });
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

/// A Sparkplug B message type (the third topic level).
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

    /// The message type a topic level names; `None` for any other word
    /// (host `STATE` included).
    pub fn parse(level: &str) -> Option<Self> {
        Some(match level {
            "NBIRTH" => Self::NBirth,
            "NDEATH" => Self::NDeath,
            "NDATA" => Self::NData,
            "DBIRTH" => Self::DBirth,
            "DDEATH" => Self::DDeath,
            "DDATA" => Self::DData,
            "NCMD" => Self::NCmd,
            "DCMD" => Self::DCmd,
            _ => return None,
        })
    }

    /// Whether the topic of this type names a device.
    pub const fn is_device(self) -> bool {
        matches!(self, Self::DBirth | Self::DDeath | Self::DData | Self::DCmd)
    }
}

/// Sparkplug B datatypes this codec writes (codes from `sparkplug_b.proto`).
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
    Bytes,
    Template,
}

impl DataType {
    /// Every datatype this codec writes.
    pub const WRITTEN: [Self; 15] = [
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
        Self::Bytes,
        Self::Template,
    ];

    /// The specification names of every datatype this codec writes (what a write profile's
    /// datatype names are checked against when it loads).
    pub fn names() -> impl Iterator<Item = &'static str> {
        Self::WRITTEN
            .into_iter()
            .filter_map(|datatype| Self::name_of(datatype.code()))
    }

    /// The Kyubi value kind a value of this datatype carries (`i16`, `f64`, `bool`, `text`,
    /// `bytes`, `time` for a date-time); `None` for a Template, which is never a value's datatype.
    pub const fn carries(self) -> Option<&'static str> {
        Some(match self {
            Self::Int8 => "i8",
            Self::Int16 => "i16",
            Self::Int32 => "i32",
            Self::Int64 => "i64",
            Self::UInt8 => "u8",
            Self::UInt16 => "u16",
            Self::UInt32 => "u32",
            Self::UInt64 => "u64",
            Self::Float => "f32",
            Self::Double => "f64",
            Self::Boolean => "bool",
            Self::String => "text",
            Self::DateTime => "time",
            Self::Bytes => "bytes",
            Self::Template => return None,
        })
    }

    /// Each datatype a value is written as, by its specification name, with the value kind it
    /// carries: what the composition root injects into the CLR's write profiles
    /// (`kyubi_clr::output::Formats::with_metric_datatypes`), checked when a profile loads.
    pub fn value_kinds() -> impl Iterator<Item = (&'static str, &'static str)> {
        Self::WRITTEN
            .into_iter()
            .filter_map(|datatype| Some((Self::name_of(datatype.code())?, datatype.carries()?)))
    }

    /// The datatypes a metric property is written as ([`PropertyValue`]'s; the specification
    /// has no bytes or template property).
    pub const PROPERTY: [Self; 10] = [
        Self::UInt8,
        Self::Int32,
        Self::Int64,
        Self::UInt32,
        Self::UInt64,
        Self::String,
        Self::Float,
        Self::Double,
        Self::Boolean,
        Self::DateTime,
    ];

    /// The value kinds a metric property carries: what the composition root injects beside
    /// [`Self::value_kinds`], so the CLR never knows which kinds a property cannot hold.
    pub fn property_kinds() -> impl Iterator<Item = &'static str> {
        Self::PROPERTY.into_iter().filter_map(Self::carries)
    }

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
            Self::Bytes => 17,
            Self::Template => 19,
        }
    }

    /// The datatype a payload encoding is written as.
    pub fn of(encoding: PayloadEncoding) -> Self {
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

    /// A writable datatype by its specification name (`Int16`, `Boolean`, ...).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::WRITTEN
            .into_iter()
            .find(|datatype| Self::name_of(datatype.code()) == Some(name))
    }

    /// The specification's name of any datatype code, including the ones this
    /// codec reads but never writes; `None` for an unknown code.
    pub const fn name_of(code: u32) -> Option<&'static str> {
        Some(match code {
            1 => "Int8",
            2 => "Int16",
            3 => "Int32",
            4 => "Int64",
            5 => "UInt8",
            6 => "UInt16",
            7 => "UInt32",
            8 => "UInt64",
            9 => "Float",
            10 => "Double",
            11 => "Boolean",
            12 => "String",
            13 => "DateTime",
            14 => "Text",
            15 => "UUID",
            17 => "Bytes",
            18 => "File",
            19 => "Template",
            _ => return None,
        })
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

/// A metric property value; `None` is published `is_null`. The specification's property types
/// are the integers, Float, Double, Boolean, String, DateTime, Text and property sets; it has no
/// bytes property, so none is written here (a write profile refuses one when it loads).
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    /// Type UInt8 (a quality class code).
    UInt8(Option<u8>),
    /// Type Int32 (a signed code, such as the quality a SCADA reads).
    Int32(Option<i32>),
    /// Type Int64.
    Int64(Option<i64>),
    /// Type UInt32.
    UInt32(Option<u32>),
    /// Type UInt64.
    UInt64(Option<u64>),
    /// Type String.
    String(Option<String>),
    /// Type Float.
    Float(Option<f32>),
    /// Type Double.
    Double(Option<f64>),
    /// Type Boolean.
    Boolean(Option<bool>),
    /// Type DateTime: milliseconds since the epoch.
    DateTime(Option<u64>),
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

impl MetricValue {
    /// A native integer written as `datatype`; `None` when the value does not
    /// fit that type exactly or the type holds no number (string, bytes,
    /// template). A boolean takes 0 or 1 only.
    pub fn integer(datatype: DataType, value: i64) -> Option<Self> {
        use DataType as D;
        Some(match datatype {
            // Signed values up to 32 bits travel as two's complement in `int_value`.
            D::Int8 => Self::Int(i32::from(i8::try_from(value).ok()?).cast_unsigned()),
            D::Int16 => Self::Int(i32::from(i16::try_from(value).ok()?).cast_unsigned()),
            D::Int32 => Self::Int(i32::try_from(value).ok()?.cast_unsigned()),
            D::Int64 => Self::Long(value.cast_unsigned()),
            D::UInt8 => Self::Int(u32::from(u8::try_from(value).ok()?)),
            D::UInt16 => Self::Int(u32::from(u16::try_from(value).ok()?)),
            D::UInt32 => Self::Int(u32::try_from(value).ok()?),
            D::UInt64 => Self::Long(u64::try_from(value).ok()?),
            // Milliseconds since the epoch, never before it.
            D::DateTime => Self::Long(u64::try_from(value).ok()?),
            D::Float => {
                let exact = i32::try_from(value)
                    .ok()
                    .filter(|v| v.unsigned_abs() <= 1 << 24)?;
                #[expect(clippy::cast_precision_loss, reason = "range checked: exact in f32")]
                Self::Float(exact as f32)
            }
            D::Double => {
                let exact = Some(value).filter(|v| v.unsigned_abs() <= 1 << 53)?;
                #[expect(clippy::cast_precision_loss, reason = "range checked: exact in f64")]
                Self::Double(exact as f64)
            }
            D::Boolean => match value {
                0 => Self::Boolean(false),
                1 => Self::Boolean(true),
                _ => return None,
            },
            D::String | D::Bytes | D::Template => return None,
        })
    }
}

/// Where a command goes: an edge node (NCMD) or one of its devices (DCMD).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTarget {
    /// The group.
    pub group: SparkplugId,
    /// The edge node.
    pub node: SparkplugId,
    /// The device; `None` sends NCMD to the edge node itself.
    pub device: Option<SparkplugId>,
    /// The metric name as the node's birth names it.
    pub metric: String,
    /// The metric's datatype as born.
    pub datatype: DataType,
}

/// One command message setting one metric: NCMD for a node, DCMD for a device.
/// Commands carry no `seq` (the node's sequence counts what it publishes).
pub fn command(target: &CommandTarget, value: MetricValue, timestamp_ms: u64) -> SparkplugMessage {
    let (kind, device) = match &target.device {
        Some(device) => (MessageType::DCmd, Some(device.as_str())),
        None => (MessageType::NCmd, None),
    };
    SparkplugMessage {
        topic: topic::format(target.group.as_str(), kind, target.node.as_str(), device),
        payload: Payload {
            timestamp: Some(timestamp_ms),
            seq: None,
            metrics: vec![Metric {
                name: Some(target.metric.clone()),
                alias: None,
                timestamp: Some(timestamp_ms),
                datatype: target.datatype,
                is_historical: false,
                value: Some(value),
                properties: Vec::new(),
            }],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_fit_their_datatype_exactly_or_are_refused() {
        use DataType as D;
        assert_eq!(
            MetricValue::integer(D::Int16, -1),
            Some(MetricValue::Int(u32::MAX))
        );
        assert_eq!(MetricValue::integer(D::Int8, 200), None);
        assert_eq!(MetricValue::integer(D::UInt16, -1), None);
        assert_eq!(
            MetricValue::integer(D::UInt16, 65535),
            Some(MetricValue::Int(65535))
        );
        assert_eq!(
            MetricValue::integer(D::Float, 1480),
            Some(MetricValue::Float(1480.0))
        );
        assert_eq!(MetricValue::integer(D::Float, (1 << 24) + 1), None);
        assert_eq!(
            MetricValue::integer(D::Boolean, 1),
            Some(MetricValue::Boolean(true))
        );
        assert_eq!(MetricValue::integer(D::Boolean, 2), None);
        assert_eq!(
            MetricValue::integer(D::DateTime, 1000),
            Some(MetricValue::Long(1000))
        );
        assert_eq!(MetricValue::integer(D::DateTime, -1), None);
        for no in [D::String, D::Bytes, D::Template] {
            assert_eq!(MetricValue::integer(no, 1), None);
        }
    }

    #[test]
    fn every_written_datatype_has_its_specification_name_and_code() {
        assert_eq!(DataType::from_name("DateTime"), Some(DataType::DateTime));
        assert_eq!(DataType::DateTime.code(), 13);
        for datatype in DataType::WRITTEN {
            let name = DataType::name_of(datatype.code()).unwrap_or_default();
            assert_eq!(DataType::from_name(name), Some(datatype));
        }
        assert_eq!(DataType::names().count(), DataType::WRITTEN.len());
        assert!(DataType::from_name("File").is_none(), "read, never written");
    }

    // The shipped write profile loading under this table is proved where the table is injected:
    // the MQTT output's composition root (kyubi-mqtt output_formats).
    #[test]
    fn every_value_datatype_carries_one_kind_and_a_template_none() {
        assert_eq!(DataType::Template.carries(), None);
        assert_eq!(DataType::value_kinds().count(), DataType::WRITTEN.len() - 1);
        assert!(DataType::value_kinds().any(|p| p == ("DateTime", "time")));
        assert!(DataType::value_kinds().any(|p| p == ("Boolean", "bool")));
    }

    #[test]
    fn a_device_command_is_dcmd_and_a_node_command_is_ncmd() {
        let id = |s: &str| SparkplugId::new(s).unwrap_or_else(|e| panic!("{e}"));
        let mut target = CommandTarget {
            group: id("plant"),
            node: id("edge01"),
            device: Some(id("pump-1")),
            metric: "Setpoints/speed".into(),
            datatype: DataType::Int16,
        };
        let value = MetricValue::Int(7);
        let message = command(&target, value.clone(), 5);
        assert_eq!(message.topic, "spBv1.0/plant/DCMD/edge01/pump-1");
        assert_eq!(message.payload.seq, None);
        assert_eq!(message.payload.metrics[0].value, Some(value.clone()));
        target.device = None;
        assert_eq!(
            command(&target, value, 5).topic,
            "spBv1.0/plant/NCMD/edge01"
        );
    }
}
