//! Development-only independent wire consumer; never installed in a package.
use prost::Message as _;
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};
use std::io::Write;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let options = MqttOptions::new(&args[1], "127.0.0.1", args[0].parse::<u16>()?);
    let (client, mut events) = AsyncClient::new(options, 16); // Disposable observer queue.
    client.subscribe("#", QoS::AtLeastOnce).await?;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&args[2])?;
    loop {
        match events.poll().await? {
            Event::Incoming(Incoming::SubAck(_)) => {
                println!("READY");
                std::io::stdout().flush()?;
            }
            Event::Incoming(Incoming::Publish(message)) => {
                let receipts = if message.topic.contains("/DDATA/") {
                    let payload = kyubi_mqtt::sparkplug_proto::Payload::decode(&*message.payload)?;
                    payload.metrics.into_iter().flat_map(|metric| {
                        // Session payload sequence changes after birth; immutable metric
                        // evidence must remain identical when an uncheckpointed fact replays.
                        let evidence=metric.encode_to_vec();
                        metric.properties.into_iter().flat_map(|props| props.keys.into_iter().zip(props.values))
                            .filter_map(move |(key,value)| match (key.as_str(),value.value) {
                                ("seq",Some(kyubi_mqtt::sparkplug_proto::property_value::Value::LongValue(seq)))=>Some((seq,Some(evidence.clone()))),
                                _=>None,
                            }).collect::<Vec<_>>()
                    }).collect::<Vec<_>>()
                } else if message.topic.ends_with("/state") {
                    // The readable JSON body names its sealed record's position.
                    let value: serde_json::Value = serde_json::from_slice(&message.payload)?;
                    value
                        .get("position")
                        .and_then(serde_json::Value::as_u64)
                        .map(|seq| (seq, None))
                        .into_iter()
                        .collect()
                } else {
                    vec![]
                };
                for (sequence, evidence) in receipts {
                    writeln!(
                        file,
                        "{}",
                        serde_json::json!({"topic":message.topic,"sequence":sequence,"payload":message.payload.as_ref(),"evidence":evidence})
                    )?;
                }
                file.flush()?;
            }
            _ => {}
        }
    }
}
