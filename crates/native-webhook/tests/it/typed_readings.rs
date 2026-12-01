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
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

const WITH_BIRTHS: &str =
    include_str!("../../../native-mqtt-in/tests/fixtures/sparkplug_typed.txt");
const DDATA_ONLY: &str =
    include_str!("../../../native-mqtt-in/tests/fixtures/sparkplug_ddata_only.txt");

const RECEIVER_PORT: &str = "KYUBI_TYPED_READINGS_TEST_PORT";
const RECEIPT_DIR: &str = "KYUBI_TYPED_READINGS_RECEIPTS";

struct Receiver {
    port: u16,
    directory: PathBuf,
    _owner: Option<tempfile::TempDir>,
}

impl Receiver {
    async fn open() -> Self {
        if let Some(port) = std::env::var_os(RECEIVER_PORT) {
            return Self {
                port: port.to_str().unwrap().parse().unwrap(),
                directory: std::env::var_os(RECEIPT_DIR).unwrap().into(),
                _owner: None,
            };
        }
        let directory = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Router::new()
            .route("/events/{id}", post(record))
            .with_state(directory.path().to_owned());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            port,
            directory: directory.path().to_owned(),
            _owner: Some(directory),
        }
    }
}

async fn record(
    State(directory): State<PathBuf>,
    Path(id): Path<u64>,
    Json(body): Json<serde_json::Value>,
) -> StatusCode {
    // A response confirms that the child can read this body. Only append to a registered batch.
    let mut receipt = match std::fs::OpenOptions::new()
        .append(true)
        .open(directory.join(id.to_string()))
    {
        Ok(file) => file,
        Err(_) => return StatusCode::NOT_FOUND,
    };
    writeln!(receipt, "{body}").unwrap();
    StatusCode::OK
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
    let positions: Vec<u64> = envelopes.iter().map(|e| e.id().get()).collect();
    let envelopes = kyubi_adapter_contract::adapter_sink::with_opened(
        kyubi_adapter_contract::adapter_sink::decode_delivery(&bytes, &old).unwrap(),
        &opened,
    )
    .unwrap();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let id =
        (u64::from(std::process::id()) << 32) | u64::from(NEXT.fetch_add(1, Ordering::Relaxed));
    let receiver = Receiver::open().await;
    let receipt = receiver.directory.join(id.to_string());
    std::fs::File::create_new(&receipt).unwrap();
    let url = format!("http://127.0.0.1:{}/events/{id}", receiver.port);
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
    let bodies: Vec<serde_json::Value> = std::fs::read_to_string(&receipt)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    std::fs::remove_file(receipt).unwrap();
    assert_eq!(bodies.len(), recording.lines().count());
    for body in bodies {
        // The device clock is the reading's time; the body names the sealed record it came
        // from (its audit headers carry its hash).
        assert_eq!(body["readable"]["time"], 1_700_000_000_000_i64, "{body}");
        assert!(
            body["position"]
                .as_u64()
                .is_some_and(|p| positions.contains(&p)),
            "the body names its sealed record: {body}"
        );
        out.push(body["readable"].clone());
    }
    out
}

/// Point, value kind, value and quality of each readable part.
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
                r["value_kind"].clone(),
                r["value"].clone(),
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
            // The first value is sealed before its birth described the point: one value rule
            // for every output (hole 58), at most uncertain (class code 2).
            (p("Temp"), json!("f64"), json!(21.5), json!(2)),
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
            // No birth ever described these points: every value is at most uncertain (class
            // code 2, hole 58), a good one too.
            (p("Level"), json!("f64"), json!(3.9568), json!(2)),
            (p("Speed"), json!("i64"), json!(1450), json!(2)),
            (p("Running"), json!("bool"), json!(true), json!(2)),
            (p("Mode"), json!("text"), json!("auto"), json!(2)),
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
#[tokio::test]
async fn fifty_rounds_of_typed_webhook_delivery() {
    let binary = std::env::current_exe().unwrap();
    let receiver = Receiver::open().await;
    for round in 1..=50 {
        let result = tokio::process::Command::new(&binary)
            .env(RECEIVER_PORT, receiver.port.to_string())
            .env(RECEIPT_DIR, &receiver.directory)
            .args([
                &*own_module!(),
                "--skip",
                "fifty_rounds_of_typed_webhook_delivery",
            ])
            .output()
            .await
            .unwrap();
        assert!(
            result.status.success(),
            "round {round}/50 failed:\n{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
    }
}
