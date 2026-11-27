//! Sparkplug readings recorded by native-mqtt-in (EXAMPLE names), sealed as the engine seals
//! them, delivered by the webhook to a local receiver: each body carries the point (the raw
//! address until named), the typed value, its quality and source time, never the sample
//! document as opaque text.
#![allow(clippy::unwrap_used)]
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::post,
};
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, QualityClass,
    RawReading, Record, RunId, SourceChannel, SourceQuality, TimestampMs,
};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_sink_process::server::Backend;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

const WITH_BIRTHS: &str = include_str!("../../native-mqtt-in/tests/fixtures/sparkplug_typed.txt");
const DDATA_ONLY: &str =
    include_str!("../../native-mqtt-in/tests/fixtures/sparkplug_ddata_only.txt");

type Bodies = Arc<Mutex<BTreeMap<u64, Vec<serde_json::Value>>>>;

/// Child test processes share the parent's listening socket through its loopback endpoint.
/// Each child still starts its own runtimes and opens a fresh native client for each batch.
const RECEIVER_PORT: &str = "KYUBI_TYPED_READINGS_TEST_PORT";

fn receiver_port() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        if let Some(port) = std::env::var_os(RECEIVER_PORT) {
            return port.to_str().unwrap().parse().unwrap();
        }
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Router::new()
            .route("/events/{id}", post(record).get(take_batch))
            .with_state(Bodies::default());
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                    axum::serve(listener, app).await.unwrap();
                });
        });
        port
    })
}

async fn record(
    State(bodies): State<Bodies>,
    Path(id): Path<u64>,
    Json(body): Json<serde_json::Value>,
) -> StatusCode {
    bodies.lock().unwrap().entry(id).or_default().push(body);
    StatusCode::OK
}

async fn take_batch(
    State(bodies): State<Bodies>,
    Path(id): Path<u64>,
) -> Result<Json<Vec<serde_json::Value>>, StatusCode> {
    bodies
        .lock()
        .unwrap()
        .remove(&id)
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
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
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let id =
        (u64::from(std::process::id()) << 32) | u64::from(NEXT.fetch_add(1, Ordering::Relaxed));
    let url = format!("http://127.0.0.1:{}/events/{id}", receiver_port());
    let mut settings: SetupDraft = native_webhook::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("endpoint".into(), url.clone());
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
    let bodies: Vec<serde_json::Value> =
        native_webhook::client(&native_webhook::DOCUMENTS.delivery().unwrap())
            .unwrap()
            .get(url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(bodies.len(), recording.lines().count());
    for body in bodies {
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
    let port = receiver_port().to_string();
    for round in 1..=50 {
        let result = std::process::Command::new(&binary)
            .env(RECEIVER_PORT, &port)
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
