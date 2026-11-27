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

const WITH_BIRTHS: &str = include_str!("../../native-mqtt-in/tests/fixtures/sparkplug_typed.txt");
const DDATA_ONLY: &str =
    include_str!("../../native-mqtt-in/tests/fixtures/sparkplug_ddata_only.txt");

/// A receiver that answers 200 to each request and hands back each JSON body.
async fn receiver() -> (
    String,
    tokio::sync::mpsc::UnboundedReceiver<serde_json::Value>,
) {
    // Both listener bind and the client's first connect allocate a loopback port.
    // Keep other fixture setups out until the real HTTP connection is established.
    static CONNECT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let guard = CONNECT.lock().await;
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_reuseaddr(false).unwrap();
    socket
        .bind((std::net::Ipv4Addr::LOCALHOST, 0).into())
        .unwrap();
    // Each receiver serves one webhook client, which sends its requests serially.
    const CLIENTS_PER_RECEIVER: u32 = 1;
    let listener = socket.listen(CLIENTS_PER_RECEIVER).unwrap();
    let url = format!("http://{}/events", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut connecting = Some(guard);
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            drop(connecting.take());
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

/// The recording (address, quality, sealed payload per line) sealed as the host seals a
/// source's readings, delivered by the webhook; each body's readable part, in order.
async fn delivered(recording: &str, encrypted: bool) -> Vec<serde_json::Value> {
    let log = LogId::raw(EdgeId::new("example-edge").unwrap());
    let mut chain = Chain::new(log.clone());
    let envelopes: Vec<_> = recording
        .lines()
        .map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (address, quality, payload) = (
                parts.next().unwrap(),
                parts.next().unwrap(),
                parts.next().unwrap(),
            );
            let reading = Record::RawPayload(RawReading {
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
                source_quality: quality.parse::<u8>().ok().map(|q| SourceQuality {
                    class: QualityClass::from_code(q).unwrap(),
                    native: None,
                }),
                late: None,
            });
            if encrypted {
                // Stored as another record (as an Encrypted one is), opened by the host.
                let stored = kyubi_core::testing::sample_records(1..2).remove(0);
                chain.append(stored).unwrap().opened(reading)
            } else {
                chain.append(reading).unwrap()
            }
        })
        .collect();
    // Through the process boundary as the host sends it: sealed bytes, opened records beside.
    let (bytes, old) = kyubi_adapter_contract::adapter_sink::to_delivery(&envelopes);
    let opened = kyubi_adapter_contract::adapter_sink::opened_of(&envelopes);
    assert_eq!(opened.len(), if encrypted { envelopes.len() } else { 0 });
    let evidence: Vec<String> = envelopes
        .iter()
        .map(|e| kyubi_fs::hex::encode(&e.to_bytes()))
        .collect();
    let envelopes = kyubi_adapter_contract::adapter_sink::with_opened(
        kyubi_adapter_contract::adapter_sink::decode_delivery(&bytes, &old).unwrap(),
        &opened,
    )
    .unwrap();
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
    let mut out = Vec::new();
    for _ in 0..recording.lines().count() {
        let body = bodies.recv().await.unwrap();
        assert_eq!(
            body["readable"]["source_time_ms"], 1_700_000_000_000_i64,
            "{body}"
        );
        let text = body.to_string();
        assert!(
            evidence.iter().any(|e| text.contains(e.as_str())),
            "the evidence is the sealed original: {body}"
        );
        out.push(body["readable"].clone());
    }
    out
}

/// Point, value type, value and quality of each readable part.
fn shown(
    readable: &[serde_json::Value],
) -> Vec<(
    String,
    serde_json::Value,
    serde_json::Value,
    serde_json::Value,
)> {
    readable
        .iter()
        .map(|r| {
            (
                r["point"].as_str().unwrap().to_owned(),
                r["value_type"].clone(),
                [
                    &r["value_f64"],
                    &r["value_bool"],
                    &r["value_i64"],
                    &r["value_text"],
                ]
                .into_iter()
                .find(|v| !v.is_null())
                .cloned()
                .unwrap_or_default(),
                r["quality"].clone(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn sparkplug_readings_reach_the_webhook_as_point_value_and_time() {
    let p = |k: &str| format!("EXAMPLE/Edge1/Line1/{k}");
    use serde_json::json;
    assert_eq!(
        shown(&delivered(WITH_BIRTHS, false).await),
        [
            (p("Temp"), json!("f64"), json!(21.5), json!(null)),
            (p("Temp"), json!("f64"), json!(21.75), json!(null)),
            (p("Running"), json!("bool"), json!(true), json!(null)),
            (p("Count"), json!("i64"), json!(40), json!(null)),
            (p("Count"), json!("i64"), json!(41), json!(null)),
        ]
    );
}

/// DDATA only, never a birth (Kyubi joined a running edge node): every value present.
#[tokio::test(flavor = "multi_thread")]
async fn ddata_without_any_birth_reaches_the_webhook_with_its_values() {
    let p = |k: &str| format!("EXAMPLE/Edge2/Mixer/Area1/Tank1/{k}");
    use serde_json::json;
    assert_eq!(
        shown(&delivered(DDATA_ONLY, false).await),
        [
            (p("Level"), json!("f64"), json!(3.9568), json!(null)),
            (p("Speed"), json!("i64"), json!(1450), json!(1)),
            (p("Running"), json!("bool"), json!(true), json!(null)),
            (p("Mode"), json!("text"), json!("auto"), json!(null)),
        ]
    );
}

/// Encryption at rest on: the host opens each record for the output; the readable values are
/// the same as with it off, and the evidence stays the encrypted original.
#[tokio::test(flavor = "multi_thread")]
async fn with_encryption_at_rest_the_webhook_still_carries_values() {
    assert_eq!(
        shown(&delivered(DDATA_ONLY, true).await),
        shown(&delivered(DDATA_ONLY, false).await)
    );
    assert!(
        shown(&delivered(DDATA_ONLY, true).await)
            .iter()
            .all(|r| !r.2.is_null())
    );
}

/// Each round starts the ordinary three concurrent cases in a fresh process and runtime.
#[test]
fn fifty_rounds_of_typed_webhook_delivery() {
    let binary = std::env::current_exe().unwrap();
    for round in 1..=50 {
        let result = std::process::Command::new(&binary)
            .args(["--skip", "fifty_rounds_of_typed_webhook_delivery"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "round {round}/50 failed:\n{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
    }
}
