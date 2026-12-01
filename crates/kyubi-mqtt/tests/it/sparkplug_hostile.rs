//! A Sparkplug payload from a broker is untrusted bytes: damaged, cut short or padded, the
//! codec's decoder refuses it, never a panic (the shared hostile-input pass, `kyubi_clr::proof`).
#![allow(clippy::unwrap_used)]
use kyubi_sparkplug::{CommandTarget, DataType, MetricValue, SparkplugId};

#[test]
fn a_hostile_payload_is_refused_never_a_panic() {
    let target = CommandTarget {
        group: SparkplugId::new("plant").unwrap(),
        node: SparkplugId::new("edge01").unwrap(),
        device: Some(SparkplugId::new("pump-1").unwrap()),
        metric: "Setpoints/speed".into(),
        datatype: DataType::Int16,
    };
    let message = kyubi_sparkplug::command(&target, MetricValue::Int(42), 1);
    let seed = kyubi_sparkplug::proto::encode(&message.payload);
    kyubi_clr::proof::hostile_bytes(&[seed], |bytes| {
        kyubi_sparkplug::proto::decode(bytes).map_or(true, |p| p.metrics.len() <= bytes.len())
    })
    .unwrap();
}
