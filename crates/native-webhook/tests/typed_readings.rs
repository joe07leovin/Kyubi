//! Sparkplug readings recorded by native-mqtt-in (EXAMPLE names), sealed as the engine seals
//! them, delivered by the webhook to a local receiver: each body carries the point (the raw
//! address until named), the typed value, its quality and source time, never the sample
//! document as opaque text.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, QualityClass,
    RawReading, Record, RunId, SourceChannel, SourceQuality, TimestampMs,
};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_sink_process::server::Backend;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const RECORDING: &str = include_str!("../../native-mqtt-in/tests/fixtures/sparkplug_typed.txt");

/// A receiver that answers 200 to each request and hands back each JSON body.
async fn receiver() -> (
    String,
    tokio::sync::mpsc::UnboundedReceiver<serde_json::Value>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/events", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                loop {
                    let mut chunk = [0u8; 4096];
                    let n = socket.read(&mut chunk).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = std::str::from_utf8(&buf[..end])
                        .unwrap()
                        .to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map(|v| v.trim().parse().unwrap())
                        .unwrap_or(0);
                    if buf.len() < end + 4 + length {
                        continue;
                    }
                    let body = buf[end + 4..end + 4 + length].to_vec();
                    buf.drain(..end + 4 + length);
                    tx.send(serde_json::from_slice(&body).unwrap()).unwrap();
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
                        .await
                        .unwrap();
                }
            });
        }
    });
    (url, rx)
}

#[tokio::test(flavor = "multi_thread")]
async fn sparkplug_readings_reach_the_webhook_as_point_value_and_time() {
    let log = LogId::raw(EdgeId::new("example-edge").unwrap());
    let mut chain = Chain::new(log.clone());
    let envelopes: Vec<_> = RECORDING
        .lines()
        .map(|line| {
            let (address, payload) = line.split_once('\t').unwrap();
            let before_birth = payload.contains("no_birth_seen");
            chain
                .append(Record::RawPayload(RawReading {
                    channel: SourceChannel {
                        device: DeviceId::new("example-broker").unwrap(),
                        adapter: "native-mqtt-in".into(),
                        address: ChannelAddress::new(address).unwrap(),
                        encoding: PayloadEncoding::Json,
                    },
                    payload: payload.as_bytes().to_vec().into(),
                    run: RunId::new(1),
                    t_wall: TimestampMs::new(1_700_000_000_500),
                    t_mono: MonoNs::new(0),
                    t_origin: Some(TimestampMs::new(1_700_000_000_000)),
                    source_id: None,
                    source_quality: before_birth.then_some(SourceQuality {
                        class: QualityClass::Uncertain,
                        native: None,
                    }),
                    late: None,
                }))
                .unwrap()
        })
        .collect();
    let (url, mut bodies) = receiver().await;
    let mut settings: SetupDraft = native_webhook::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("endpoint".into(), url);
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        SecretValue::new("EXAMPLE-TOKEN".into(), 64.try_into().unwrap()).unwrap(),
    );
    let mut sink = native_webhook::Native::default();
    sink.open(log, settings, Vec::new(), credentials)
        .await
        .unwrap();
    sink.deliver(envelopes).await.unwrap();
    let mut got = Vec::new();
    for _ in 0..RECORDING.lines().count() {
        let body = bodies.recv().await.unwrap();
        let r = &body["readable"];
        assert_eq!(r["source_time_ms"], 1_700_000_000_000_i64, "{body}");
        got.push((
            r["point"].as_str().unwrap().to_owned(),
            r["value_type"].clone(),
            [&r["value_f64"], &r["value_bool"], &r["value_i64"]]
                .into_iter()
                .find(|v| !v.is_null())
                .cloned()
                .unwrap_or_default(),
            r["quality"].clone(),
        ));
    }
    let p = |k: &str| format!("EXAMPLE/Edge1/Line1/{k}");
    use serde_json::json;
    assert_eq!(
        got,
        [
            (p("Temp"), json!("f64"), json!(21.5), json!(2)),
            (p("Temp"), json!("f64"), json!(21.75), json!(null)),
            (p("Running"), json!("bool"), json!(true), json!(null)),
            (p("Count"), json!("i64"), json!(40), json!(null)),
            (p("Count"), json!("i64"), json!(41), json!(null)),
        ]
    );
}
