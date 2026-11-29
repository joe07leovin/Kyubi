//! Sparkplug B protobuf types (ADR 0018, M6 step 7), hand-derived with
//! `prost` from `sparkplug_b.proto` (Eclipse Tahu; vendored in
//! kyubi-mqtt `tests/fixtures/sparkplug/`). Only the fields the output writes are declared;
//! the rest (metadata, datasets, template parameters, extensions) are skipped
//! on decode.

use crate::{self as sp, MetricValue, PropertyValue as SpProp};
use prost::Message;

/// `Payload`.
#[derive(Clone, PartialEq, Message)]
pub struct Payload {
    /// Message time, ms.
    #[prost(uint64, optional, tag = "1")]
    pub timestamp: Option<u64>,
    /// Metrics.
    #[prost(message, repeated, tag = "2")]
    pub metrics: Vec<Metric>,
    /// Sparkplug `seq`.
    #[prost(uint64, optional, tag = "3")]
    pub seq: Option<u64>,
    /// UUID (unused).
    #[prost(string, optional, tag = "4")]
    pub uuid: Option<String>,
    /// Body (unused).
    #[prost(bytes = "vec", optional, tag = "5")]
    pub body: Option<Vec<u8>>,
}

/// `Payload.Metric`.
#[derive(Clone, PartialEq, Message)]
pub struct Metric {
    /// Name.
    #[prost(string, optional, tag = "1")]
    pub name: Option<String>,
    /// Alias.
    #[prost(uint64, optional, tag = "2")]
    pub alias: Option<u64>,
    /// Source time, ms.
    #[prost(uint64, optional, tag = "3")]
    pub timestamp: Option<u64>,
    /// `DataType` code.
    #[prost(uint32, optional, tag = "4")]
    pub datatype: Option<u32>,
    /// Historical.
    #[prost(bool, optional, tag = "5")]
    pub is_historical: Option<bool>,
    /// Transient (unused).
    #[prost(bool, optional, tag = "6")]
    pub is_transient: Option<bool>,
    /// Null.
    #[prost(bool, optional, tag = "7")]
    pub is_null: Option<bool>,
    /// Properties.
    #[prost(message, optional, tag = "9")]
    pub properties: Option<PropertySet>,
    /// Value.
    #[prost(oneof = "metric::Value", tags = "10, 11, 12, 13, 14, 15, 16, 18")]
    pub value: Option<metric::Value>,
}

/// `Payload.Template` (parameters are not written).
#[derive(Clone, PartialEq, Message)]
pub struct Template {
    /// Definition version.
    #[prost(string, optional, tag = "1")]
    pub version: Option<String>,
    /// Members.
    #[prost(message, repeated, tag = "2")]
    pub metrics: Vec<Metric>,
    /// An instance's definition.
    #[prost(string, optional, tag = "4")]
    pub template_ref: Option<String>,
    /// A definition.
    #[prost(bool, optional, tag = "5")]
    pub is_definition: Option<bool>,
}

/// `Payload.Metric` nested types.
pub mod metric {
    /// The `value` oneof.
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Value {
        /// `int_value`.
        #[prost(uint32, tag = "10")]
        IntValue(u32),
        /// `long_value`.
        #[prost(uint64, tag = "11")]
        LongValue(u64),
        /// `float_value`.
        #[prost(float, tag = "12")]
        FloatValue(f32),
        /// `double_value`.
        #[prost(double, tag = "13")]
        DoubleValue(f64),
        /// `boolean_value`.
        #[prost(bool, tag = "14")]
        BooleanValue(bool),
        /// `string_value`.
        #[prost(string, tag = "15")]
        StringValue(String),
        /// `bytes_value`.
        #[prost(bytes = "vec", tag = "16")]
        BytesValue(Vec<u8>),
        /// `template_value`.
        #[prost(message, tag = "18")]
        TemplateValue(super::Template),
    }
}

/// `Payload.PropertySet`.
#[derive(Clone, PartialEq, Message)]
pub struct PropertySet {
    /// Keys.
    #[prost(string, repeated, tag = "1")]
    pub keys: Vec<String>,
    /// Values, one per key.
    #[prost(message, repeated, tag = "2")]
    pub values: Vec<PropertyValue>,
}

/// `Payload.PropertyValue`.
#[derive(Clone, PartialEq, Message)]
pub struct PropertyValue {
    /// `DataType` code.
    #[prost(uint32, optional, tag = "1")]
    pub r#type: Option<u32>,
    /// Null.
    #[prost(bool, optional, tag = "2")]
    pub is_null: Option<bool>,
    /// Value.
    #[prost(oneof = "property_value::Value", tags = "3, 4, 5, 6, 7, 8")]
    pub value: Option<property_value::Value>,
}

/// `Payload.PropertyValue` nested types.
pub mod property_value {
    /// The `value` oneof (the variants Kokonoe writes).
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Value {
        /// `int_value`.
        #[prost(uint32, tag = "3")]
        IntValue(u32),
        /// `long_value`.
        #[prost(uint64, tag = "4")]
        LongValue(u64),
        /// `float_value`.
        #[prost(float, tag = "5")]
        FloatValue(f32),
        /// `double_value`.
        #[prost(double, tag = "6")]
        DoubleValue(f64),
        /// `boolean_value`.
        #[prost(bool, tag = "7")]
        BooleanValue(bool),
        /// `string_value`.
        #[prost(string, tag = "8")]
        StringValue(String),
    }
}

fn property(value: &SpProp) -> PropertyValue {
    use property_value::Value as V;
    use sp::DataType as D;
    let (datatype, v) = match value {
        SpProp::UInt8(v) => (D::UInt8, v.map(|x| V::IntValue(u32::from(x)))),
        // Sparkplug carries a signed 32-bit value in `int_value` as its two's-complement bits.
        SpProp::Int32(v) => (
            D::Int32,
            v.map(|x| V::IntValue(u32::from_ne_bytes(x.to_ne_bytes()))),
        ),
        // And a signed 64-bit value in `long_value`, the same way.
        SpProp::Int64(v) => (D::Int64, v.map(|x| V::LongValue(x.cast_unsigned()))),
        SpProp::UInt32(v) => (D::UInt32, v.map(V::IntValue)),
        SpProp::UInt64(v) => (D::UInt64, v.map(V::LongValue)),
        SpProp::String(v) => (D::String, v.clone().map(V::StringValue)),
        SpProp::Float(v) => (D::Float, v.map(V::FloatValue)),
        SpProp::Double(v) => (D::Double, v.map(V::DoubleValue)),
        SpProp::Boolean(v) => (D::Boolean, v.map(V::BooleanValue)),
        SpProp::DateTime(v) => (D::DateTime, v.map(V::LongValue)),
    };
    let code = datatype.code();
    PropertyValue {
        r#type: Some(code),
        is_null: v.is_none().then_some(true),
        value: v,
    }
}

fn metric(m: &sp::Metric) -> Metric {
    use metric::Value as V;
    let value = m.value.as_ref().map(|v| match v {
        MetricValue::Int(x) => V::IntValue(*x),
        MetricValue::Long(x) => V::LongValue(*x),
        MetricValue::Float(x) => V::FloatValue(*x),
        MetricValue::Double(x) => V::DoubleValue(*x),
        MetricValue::Boolean(x) => V::BooleanValue(*x),
        MetricValue::String(x) => V::StringValue(x.clone()),
        MetricValue::Bytes(x) => V::BytesValue(x.clone()),
        MetricValue::Template(t) => V::TemplateValue(Template {
            version: t.version.clone(),
            metrics: t.metrics.iter().map(metric).collect(),
            template_ref: t.template_ref.clone(),
            is_definition: Some(t.is_definition),
        }),
    });
    let properties = (!m.properties.is_empty()).then(|| PropertySet {
        keys: m.properties.iter().map(|p| p.key.to_owned()).collect(),
        values: m.properties.iter().map(|p| property(&p.value)).collect(),
    });
    Metric {
        name: m.name.clone(),
        alias: m.alias,
        timestamp: m.timestamp,
        datatype: Some(m.datatype.code()),
        is_historical: m.is_historical.then_some(true),
        is_transient: None,
        is_null: value.is_none().then_some(true),
        properties,
        value,
    }
}

/// The protobuf form of a core payload.
pub fn to_proto(payload: &sp::Payload) -> Payload {
    Payload {
        timestamp: payload.timestamp,
        metrics: payload.metrics.iter().map(metric).collect(),
        seq: payload.seq,
        uuid: None,
        body: None,
    }
}

/// Encodes a core payload as Sparkplug B protobuf bytes.
pub fn encode(payload: &sp::Payload) -> Vec<u8> {
    to_proto(payload).encode_to_vec()
}

/// Decodes Sparkplug B protobuf bytes.
pub fn decode(bytes: &[u8]) -> Result<Payload, prost::DecodeError> {
    Payload::decode(bytes)
}

/// A payload from a broker is untrusted bytes: damaged, cut short or padded, it is refused by
/// the decoder, never a panic.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod hostile {
    #[test]
    fn a_hostile_payload_is_refused_never_a_panic() {
        use crate::{CommandTarget, DataType, MetricValue, SparkplugId};
        let target = CommandTarget {
            group: SparkplugId::new("plant").unwrap(),
            node: SparkplugId::new("edge01").unwrap(),
            device: Some(SparkplugId::new("pump-1").unwrap()),
            metric: "Setpoints/speed".into(),
            datatype: DataType::Int16,
        };
        let message = crate::command(&target, MetricValue::Int(42), 1);
        let seed = crate::proto::encode(&message.payload);
        kyubi_clr::proof::hostile_bytes(&[seed], |bytes| {
            crate::proto::decode(bytes).map_or(true, |p| p.metrics.len() <= bytes.len())
        })
        .unwrap();
    }

    #[test]
    fn every_property_value_travels_with_its_specification_type_and_field() {
        use crate::PropertyValue as P;
        use crate::proto::property_value::Value as V;
        let cases = [
            (P::UInt8(Some(2)), 5, Some(V::IntValue(2))),
            (P::Int64(Some(-1)), 4, Some(V::LongValue(u64::MAX))),
            (P::Float(Some(1.5)), 9, Some(V::FloatValue(1.5))),
            (P::Boolean(Some(true)), 11, Some(V::BooleanValue(true))),
            (P::DateTime(Some(1000)), 13, Some(V::LongValue(1000))),
            (P::DateTime(None), 13, None),
        ];
        for (value, code, wire) in cases {
            let p = super::property(&value);
            assert_eq!(p.r#type, Some(code), "{value:?}");
            assert_eq!(p.is_null, wire.is_none().then_some(true), "{value:?}");
            assert_eq!(p.value, wire, "{value:?}");
        }
    }
}
