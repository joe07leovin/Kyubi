//! The value-kind matrix (holes 55 and 58) and hostile text through the webhook, as through
//! every message output: its own writer writes every value kind as its write profile says, and
//! posted to a receiver each body arrives exactly as written, hostile text as data inside the
//! body, the headers only the audit set (never text from a reading).
#![allow(clippy::unwrap_used)]
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_clr::{seal::Typed, writer::matrix};
use kyubi_core::testing::sample_log;
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_sink_process::server::Backend;
use std::sync::{Arc, Mutex};

/// Text aimed at HTTP's and JSON's syntax: a header break, a JSON breaker, a path, NUL.
const HOSTILE: &str = "evidence/../x\"},{\"injected\":1}\r\nX-Injected: 1 \u{0} \\ ; DROP TABLE";

type Seen = Arc<Mutex<Vec<(HeaderMap, Bytes)>>>;

async fn receive(State(seen): State<Seen>, headers: HeaderMap, body: Bytes) -> StatusCode {
    seen.lock().unwrap().push((headers, body));
    StatusCode::OK
}

/// A local receiver keeping every post's headers and body.
async fn receiver() -> (String, Seen) {
    let seen = Seen::default();
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let url = format!(
        "http://127.0.0.1:{}/events",
        listener.local_addr().unwrap().port()
    );
    let app = Router::new()
        .route("/events", post(receive))
        .with_state(seen.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

fn settings(url: &str) -> SetupDraft {
    let mut settings = native_webhook::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("endpoint".into(), url.into());
    settings
}

fn values() -> Vec<Typed> {
    matrix::json_values().into_iter().map(|(v, _)| v).collect()
}

/// Every value kind and its edge cases through the webhook's own writer: integers past 2^53 as
/// text, NaN and infinity as no value with a recorded loss, bytes as base64, JSON embedded.
#[test]
fn every_value_kind_goes_out_as_its_write_profile_says() {
    let mut writer = native_webhook::writer(&settings("http://127.0.0.1:1/events")).unwrap();
    writer.open(sample_log());
    let batch = writer
        .messages(&matrix::readings(&sample_log(), &values()))
        .unwrap();
    assert!(batch.refused.is_none(), "{:?}", batch.refused);
    matrix::assert_json_messages(&batch.items);
}

/// Posted: each body is exactly what the writer wrote (every value kind, and hostile text as a
/// value), and each post's headers are the audit set exactly: no text from a reading becomes a
/// header, and a header break in a value stays inside the JSON body.
#[tokio::test(flavor = "multi_thread")]
async fn posted_bodies_are_as_written_and_hostile_text_stays_in_the_body() {
    let (url, seen) = receiver().await;
    let mut values = values();
    values.push(Typed::Utf8(HOSTILE.into()));
    let envelopes = matrix::readings(&sample_log(), &values);
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        SecretValue::new("EXAMPLE-TOKEN".into(), 64.try_into().unwrap()).unwrap(),
    );
    let mut sink = native_webhook::Native::default();
    sink.open(sample_log(), settings(&url), Vec::new(), credentials)
        .await
        .unwrap();
    let through = sink.deliver(envelopes.clone()).await.unwrap();
    assert_eq!(through, envelopes.last().unwrap().id());
    let mut writer = native_webhook::writer(&settings(&url)).unwrap();
    writer.open(sample_log());
    let written = writer.messages(&envelopes).unwrap().items;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), written.len(), "one post per record");
    matrix::assert_json_messages(&written[..written.len() - 1]);
    for ((headers, body), (_, m)) in seen.iter().zip(&written) {
        assert_eq!(
            body.as_ref(),
            m.bytes(),
            "the body is what the writer wrote"
        );
        for (name, value) in m.audit().headers() {
            assert_eq!(headers.get(name).unwrap().to_str().unwrap(), value);
        }
        assert!(!headers.contains_key("x-injected"), "{headers:?}");
        for (name, value) in headers {
            let value = String::from_utf8_lossy(value.as_bytes());
            assert!(
                !value.contains("injected") && !value.contains("DROP TABLE"),
                "{name}: {value}"
            );
        }
    }
    let last: serde_json::Value = serde_json::from_slice(&seen.last().unwrap().1).unwrap();
    assert_eq!(last["readable"]["value"], HOSTILE, "{last}");
    assert!(last.get("injected").is_none(), "{last}");
}
