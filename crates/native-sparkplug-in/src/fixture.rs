//! Fixture edge node for the simulator and the Docker smoke case: one node with
//! two metrics and one device with one metric, publishing data by alias only
//! (as real edge nodes do) and rebirthing now and then.
use crate::{ProtoMetric, ProtoPayload, encode_payload, metric::Value};
use kyubi_mqtt::kokonoe_sparkplug::{BD_SEQ_METRIC, NAMESPACE};
use kyubi_mqtt_subscribe::{LastWill, publisher::Message};

/// Fixture group id.
pub const FIXTURE_GROUP: &str = "plant";
/// Fixture edge node id.
pub const FIXTURE_EDGE: &str = "edge1";
const DEVICE: &str = "dev1";
const REBIRTH_EVERY: u64 = 50;
const BD_SEQ: u64 = 0;
/// Selected fixture channels: (address, encoding).
pub const FIXTURE_CHANNELS: [(&str, &str); 3] = [
    ("plant/edge1//Counter", "u64be"),
    ("plant/edge1//Temperature", "f64be"),
    ("plant/edge1/dev1/Level", "f32be"),
];

fn topic(kind: &str, device: Option<&str>) -> String {
    match device {
        Some(device) => format!("{NAMESPACE}/{FIXTURE_GROUP}/{kind}/{FIXTURE_EDGE}/{device}"),
        None => format!("{NAMESPACE}/{FIXTURE_GROUP}/{kind}/{FIXTURE_EDGE}"),
    }
}

fn metric(name: Option<&str>, alias: u64, datatype: Option<u32>, value: Value) -> ProtoMetric {
    ProtoMetric {
        name: name.map(Into::into),
        alias: Some(alias),
        timestamp: None,
        datatype,
        is_historical: None,
        is_transient: None,
        is_null: None,
        properties: None,
        value: Some(value),
    }
}

fn message(
    kind: &str,
    device: Option<&str>,
    seq: u64,
    time: u64,
    metrics: Vec<ProtoMetric>,
) -> Message {
    Message {
        topic: topic(kind, device),
        payload: encode_payload(&ProtoPayload {
            timestamp: Some(time),
            metrics,
            seq: Some(seq),
            uuid: None,
            body: None,
        }),
        retain: false,
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The node's death certificate, registered as the MQTT will.
pub fn fixture_will() -> LastWill {
    let mut bd_seq = metric(Some(BD_SEQ_METRIC), 0, Some(8), Value::LongValue(BD_SEQ));
    bd_seq.alias = None;
    LastWill::new(
        topic("NDEATH", None),
        encode_payload(&ProtoPayload {
            timestamp: Some(now()),
            metrics: vec![bd_seq],
            seq: None,
            uuid: None,
            body: None,
        }),
        rumqttc::QoS::AtMostOnce,
        false,
    )
}

/// Messages for one publisher tick; `fresh` starts a new session with births.
pub fn fixture() -> impl FnMut(bool) -> Vec<Message> + Send + 'static {
    let mut seq = 0_u64;
    let mut ticks = 0_u64;
    let mut counter = 0_u64;
    move |fresh| {
        let time = now();
        let next = |seq: &mut u64| {
            let current = *seq;
            *seq = (*seq + 1) % 256;
            current
        };
        let mut out = Vec::new();
        ticks += 1;
        counter += 1;
        if fresh || ticks.is_multiple_of(REBIRTH_EVERY) {
            seq = 0;
            let mut bd_seq = metric(Some(BD_SEQ_METRIC), 0, Some(8), Value::LongValue(BD_SEQ));
            bd_seq.alias = None;
            out.push(message(
                "NBIRTH",
                None,
                next(&mut seq),
                time,
                vec![
                    bd_seq,
                    metric(Some("Counter"), 1, Some(8), Value::LongValue(counter)),
                    metric(Some("Temperature"), 2, Some(10), Value::DoubleValue(20.0)),
                    metric(
                        Some("Node Control/Rebirth"),
                        3,
                        Some(11),
                        Value::BooleanValue(false),
                    ),
                ],
            ));
            out.push(message(
                "DBIRTH",
                Some(DEVICE),
                next(&mut seq),
                time,
                vec![metric(Some("Level"), 4, Some(9), Value::FloatValue(0.5))],
            ));
            return out;
        }
        let temperature = 20.0 + (counter % 100) as f64 / 10.0;
        out.push(message(
            "NDATA",
            None,
            next(&mut seq),
            time,
            vec![
                metric(None, 1, None, Value::LongValue(counter)),
                metric(None, 2, None, Value::DoubleValue(temperature)),
            ],
        ));
        out.push(message(
            "DDATA",
            Some(DEVICE),
            next(&mut seq),
            time,
            vec![metric(
                None,
                4,
                None,
                Value::FloatValue((counter % 10) as f32 / 10.0),
            )],
        ));
        out
    }
}
