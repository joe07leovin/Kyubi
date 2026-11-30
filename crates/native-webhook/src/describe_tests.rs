//! The receiver's own schema (hole 49): where it may be, how far its references are followed,
//! and the whole describe against a local receiver.
use super::*;
use kyubi_adapter_contract::adapter_sink::{DescribedField, MappedLine};

fn endpoint_url() -> reqwest::Url {
    reqwest::Url::parse("https://receiver.example/in").unwrap()
}

/// "Will send" shows a body that is not a JSON object by its size and only as many bytes in hex
/// as `preview.toml` says, never the whole body; a JSON object is laid out whole.
#[test]
fn will_send_shows_a_body_only_as_far_as_its_setting() {
    let limits = preview_limits().unwrap();
    let shown = limits.shown_bytes.get();
    let body = vec![0xabu8; shown * 4];
    let text: String = shown_body(&body, &[], &limits)
        .iter()
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(
        text,
        format!("{} bytes: {}\u{2026}\n", body.len(), "ab".repeat(shown))
    );
    let json = br#"{"readable":{"value":1}}"#;
    let laid: String = shown_body(json, &[], &limits)
        .iter()
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&laid).unwrap(),
        serde_json::from_slice::<serde_json::Value>(json).unwrap()
    );
}

#[test]
fn the_schema_must_be_on_the_endpoints_own_host_and_name_a_body_schema() {
    assert!(schema_address("", &endpoint_url()).unwrap().is_none());
    let (document, pointer) = schema_address(
        "https://receiver.example/openapi.json#/components/schemas/Reading",
        &endpoint_url(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(document.path(), "/openapi.json");
    assert_eq!(pointer, "/components/schemas/Reading");
    for elsewhere in [
        "https://other.example/openapi.json#/a",
        "http://receiver.example/openapi.json#/a",
        "https://receiver.example:8443/openapi.json#/a",
    ] {
        let said = schema_address(elsewhere, &endpoint_url()).unwrap_err();
        assert!(said.to_string().contains("own host"), "{elsewhere}: {said}");
    }
    assert!(schema_address("https://receiver.example/openapi.json", &endpoint_url()).is_err());
    assert!(schema_address("https://receiver.example/o.json#a", &endpoint_url()).is_err());
}

fn limits(max_ref_depth: usize, max_nesting: usize, max_fields: usize) -> DescribeLimits {
    DescribeLimits {
        max_bytes: std::num::NonZeroUsize::new(1 << 20).unwrap(),
        max_ref_depth,
        max_nesting,
        max_fields,
    }
}

/// A schema whose ten properties each hold the schema itself grows tenfold per level: it is
/// refused at the property cap, never walked to its end (10 + 100 + 1000 + 10000 at depth 4).
#[test]
fn a_self_referencing_schema_of_ten_properties_is_refused_at_the_property_cap() {
    let properties: serde_json::Map<String, serde_json::Value> = (0..10)
        .map(|i| {
            (
                format!("p{i}"),
                serde_json::json!({"$ref": "#/components/schemas/Self"}),
            )
        })
        .collect();
    let document = serde_json::json!({"components": {"schemas": {
        "Self": {"properties": properties}
    }}});
    let shipped = describe_limits().unwrap();
    let said = body_properties(&document, "/components/schemas/Self", &shipped).unwrap_err();
    assert!(said.to_string().contains("more than"), "{said}");
    // Within the cap it is read, by level: 10 + 100 at nesting 1.
    let read =
        body_properties(&document, "/components/schemas/Self", &limits(16, 1, 2048)).unwrap();
    assert_eq!(read.len(), 110);
}

#[test]
fn references_are_followed_inside_the_document_only_and_never_without_end() {
    let document = serde_json::json!({
        "components": {"schemas": {
            "Reading": {"$ref": "#/components/schemas/Body"},
            "Body": {"properties": {
                "value": {"type": "number"},
                "readable": {"$ref": "#/components/schemas/Readable"},
                "context": {"type": "object"}
            }},
            "Readable": {"properties": {"point": {"type": "string"}, "quality": {"type": "integer"}}},
            "Tree": {"properties": {"child": {"$ref": "#/components/schemas/Tree"}}},
            "Loop": {"$ref": "#/components/schemas/Loop"},
            "Remote": {"$ref": "https://elsewhere.example/s.json#/x"}
        }}
    });
    let got = body_properties(
        &document,
        "/components/schemas/Reading",
        &limits(4, 4, 2048),
    )
    .unwrap();
    assert_eq!(got["value"], "number");
    // Nested properties by their full path, through a reference.
    assert_eq!(got["readable"], "object");
    assert_eq!(got["readable.point"], "string");
    assert_eq!(got["readable.quality"], "integer");
    assert_eq!(got["context"], "object");
    // A type that holds itself (allowed in OpenAPI) is read only as deep as allowed, never
    // without end.
    let tree = body_properties(&document, "/components/schemas/Tree", &limits(4, 2, 2048)).unwrap();
    assert_eq!(
        tree.keys().map(String::as_str).collect::<Vec<_>>(),
        ["child", "child.child", "child.child.child"]
    );
    let looped =
        body_properties(&document, "/components/schemas/Loop", &limits(4, 4, 2048)).unwrap_err();
    assert!(looped.to_string().contains("too deeply"), "{looped}");
    let remote =
        body_properties(&document, "/components/schemas/Remote", &limits(4, 4, 2048)).unwrap_err();
    assert!(remote.to_string().contains("another document"), "{remote}");
    assert!(body_properties(&document, "/nothing", &limits(4, 4, 2048)).is_err());
}

/// One HTTP exchange of the local receiver: the request's head.
async fn request_head(socket: &mut tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;
    let mut request = Vec::new();
    let mut buf = [0u8; 4096];
    while !String::from_utf8_lossy(&request).contains("\r\n\r\n") {
        let n = socket.read(&mut buf).await.unwrap();
        if n == 0 {
            break;
        }
        request.extend_from_slice(&buf[..n]);
    }
    String::from_utf8_lossy(&request).to_string()
}

/// The whole describe against a local receiver that serves its OpenAPI document with an ETag:
/// the schema types each mapped field, a field it lacks is not answered (so the check says it
/// is gone), the second read is answered "not modified" from the kept schema, and a document
/// over the byte limit is refused before it is read.
#[tokio::test]
async fn describe_reads_the_receivers_schema_keeps_it_by_etag_and_refuses_one_too_large() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let reads = std::sync::Arc::new(AtomicUsize::new(0));
    let huge = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (count, oversized) = (reads.clone(), huge.clone());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (count, oversized) = (count.clone(), oversized.clone());
            tokio::spawn(async move {
                let head = request_head(&mut socket).await;
                assert!(head.starts_with("GET /openapi.json"), "{head}");
                assert!(
                    head.to_ascii_lowercase()
                        .contains("authorization: bearer secret-token"),
                    "{head}"
                );
                count.fetch_add(1, Ordering::SeqCst);
                let reply = if oversized.load(Ordering::SeqCst) {
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        describe_limits().unwrap().max_bytes.get() + 1
                    )
                } else if head.to_ascii_lowercase().contains("if-none-match: \"v1\"") {
                    "HTTP/1.1 304 Not Modified\r\netag: \"v1\"\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned()
                } else {
                    let body = serde_json::json!({"components": {"schemas": {"Reading": {
                        "properties": {"readable": {"properties": {
                            "value": {"type": "number"}, "point": {"type": "string"},
                            // The receiver takes the shared check's second line too, so only
                            // what the body holds decides the answer.
                            "kyubi_never_written": {"type": "number"}
                        }}}
                    }}}})
                    .to_string();
                    format!(
                        "HTTP/1.1 200 OK\r\netag: \"v1\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                socket.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), format!("{base}/in"));
    settings.values.insert(
        "schema".into(),
        format!("{base}/openapi.json#/components/schemas/Reading"),
    );
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        kyubi_credentials::SecretValue::new(
            "secret-token".into(),
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .unwrap(),
    );
    let mut native = Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            Vec::new(),
            credentials,
        )
        .await
        .unwrap();
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    native.lines(vec![
        line("value", "readable.value"),
        line("signal", "readable.point"),
        line("unit", "readable.unit"),
    ]);
    let got = native.describe(vec!["readable".into()]).await.unwrap();
    assert_eq!(
        got,
        [
            DescribedField::target("readable.value", "number"),
            DescribedField::target("readable.point", "string"),
        ],
        "unit is not in the receiver's schema: not answered, so the check says it is gone"
    );
    let again = native.describe(vec!["readable".into()]).await.unwrap();
    assert_eq!(again, got, "answered from the kept schema");
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest(
            "native-webhook".into(),
            "0000000000000000000000000000000000000000000000000000000000000000".into(),
            1,
        )
        .unwrap(),
        &mut native,
        line("value", "readable.value"),
        vec!["readable".into()],
    )
    .await;
    native.lines(vec![
        line("value", "readable.value"),
        line("signal", "readable.point"),
        line("unit", "readable.unit"),
    ]);
    native.schema_cache = None;
    huge.store(true, Ordering::SeqCst);
    let said = native.describe(vec!["readable".into()]).await.unwrap_err();
    assert!(said.to_string().contains("larger than"), "{said}");
}

/// A schema sent without a length and larger than the byte limit is cut off and refused while it
/// is read; a "not modified" answer when nothing was kept is the receiver's fault, said, never
/// taken for an empty schema.
#[tokio::test]
async fn an_unannounced_oversize_schema_and_a_not_modified_without_a_kept_one_are_refused() {
    use std::sync::atomic::{AtomicU8, Ordering};
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // 0: chunked body over the limit; 1: 304 with no If-None-Match sent.
    let mode = std::sync::Arc::new(AtomicU8::new(0));
    let answer = mode.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mode = answer.load(Ordering::SeqCst);
            tokio::spawn(async move {
                let head = request_head(&mut socket).await;
                if mode == 0 {
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n")
                        .await
                        .unwrap();
                    let chunk = vec![b' '; 64 * 1024];
                    let limit = describe_limits().unwrap().max_bytes.get();
                    for _ in 0..=(limit / chunk.len() + 1) {
                        let frame = format!("{:x}\r\n", chunk.len());
                        if socket.write_all(frame.as_bytes()).await.is_err()
                            || socket.write_all(&chunk).await.is_err()
                            || socket.write_all(b"\r\n").await.is_err()
                        {
                            return;
                        }
                    }
                    let _ = socket.write_all(b"0\r\n\r\n").await;
                } else {
                    assert!(
                        !head.to_ascii_lowercase().contains("if-none-match"),
                        "{head}"
                    );
                    socket
                        .write_all(b"HTTP/1.1 304 Not Modified\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                        .await
                        .unwrap();
                }
            });
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), format!("{base}/in"));
    settings.values.insert(
        "schema".into(),
        format!("{base}/openapi.json#/components/schemas/Reading"),
    );
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        kyubi_credentials::SecretValue::new(
            "secret-token".into(),
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .unwrap(),
    );
    let mut native = Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            Vec::new(),
            credentials,
        )
        .await
        .unwrap();
    let said = native.describe(Vec::new()).await.unwrap_err();
    assert!(said.to_string().contains("larger than"), "{said}");
    mode.store(1, Ordering::SeqCst);
    let said = native.describe(Vec::new()).await.unwrap_err();
    assert!(said.to_string().contains("304"), "{said}");
}

/// The receiver's schema answered with a redirect to another host is refused, never followed
/// (the shared HTTP client's redirect policy is none): the other host is never asked, so the
/// delivery's token never reaches it.
#[tokio::test]
async fn a_schema_redirect_to_another_host_is_refused_and_the_token_never_sent() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let elsewhere_port = elsewhere.local_addr().unwrap().port();
    let asked_elsewhere = std::sync::Arc::new(AtomicUsize::new(0));
    let seen = asked_elsewhere.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = elsewhere.accept().await.unwrap();
            let seen = seen.clone();
            tokio::spawn(async move {
                let _ = request_head(&mut socket).await;
                seen.fetch_add(1, Ordering::SeqCst);
                let body = serde_json::json!({"components": {"schemas": {"Reading": {
                    "properties": {"readable": {"properties": {"value": {"type": "number"}}}}
                }}}})
                .to_string();
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK
content-length: {}
connection: close

{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            });
        }
    });
    let receiver = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = receiver.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = receiver.accept().await.unwrap();
            tokio::spawn(async move {
                let _ = request_head(&mut socket).await;
                let reply = format!(
                    "HTTP/1.1 302 Found
location: http://localhost:{elsewhere_port}/openapi.json
content-length: 0
connection: close

"
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), format!("{base}/in"));
    settings.values.insert(
        "schema".into(),
        format!("{base}/openapi.json#/components/schemas/Reading"),
    );
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        kyubi_credentials::SecretValue::new(
            "secret-token".into(),
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .unwrap(),
    );
    let mut native = Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            Vec::new(),
            credentials,
        )
        .await
        .unwrap();
    native.lines(vec![MappedLine {
        part: "value".into(),
        field: "readable.value".into(),
        layout_column: false,
    }]);
    let said = native.describe(vec!["readable".into()]).await.unwrap_err();
    assert!(said.to_string().contains("302"), "{said}");
    assert_eq!(
        asked_elsewhere.load(Ordering::SeqCst),
        0,
        "the other host was asked, so the redirect was followed"
    );
}

/// With no receiver schema named, each mapped field the body really holds is answered as this
/// output's own (unchecked): a part the readings layout does not write (unit) is not answered,
/// and of two lines for one part only the last, where the reshaped body holds it, is answered.
#[tokio::test]
async fn without_a_receiver_schema_only_what_the_body_holds_is_answered() {
    use kyubi_adapter_contract::adapter_sink::DescribedSource;
    let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), "http://127.0.0.1:9/in".into());
    settings.values.insert("schema".into(), String::new());
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        kyubi_credentials::SecretValue::new(
            "secret-token".into(),
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .unwrap(),
    );
    let mut native = Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            Vec::new(),
            credentials,
        )
        .await
        .unwrap();
    assert!(native.schema.is_none());
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest(
            "native-webhook".into(),
            "0000000000000000000000000000000000000000000000000000000000000000".into(),
            1,
        )
        .unwrap(),
        &mut native,
        line("value", "readable.value"),
        vec!["readable".into()],
    )
    .await;
    native.lines(vec![
        line("value", "readable.value"),
        line("signal", "readable.tag"),
        line("unit", "readable.unit"),
    ]);
    let got = native.describe(vec!["readable".into()]).await.unwrap();
    let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["readable.value", "readable.tag"], "{got:?}");
    assert!(got.iter().all(|f| f.source == DescribedSource::SelfMade));
    // And the body really holds them there, and no unit.
    let layout =
        kyubi_sql_sink::mapped::apply(native.layout.as_ref().unwrap(), &native.lines).unwrap();
    let log = kyubi_core::testing::sample_log();
    let envelope = kyubi_core::testing::sealed_chain(&log, 1).remove(0);
    let body: serde_json::Value =
        serde_json::from_slice(&layout.reading_body(&log, Some("Site"), &envelope).unwrap())
            .unwrap();
    assert!(body["readable"].get("value").is_some(), "{body}");
    assert!(body["readable"].get("tag").is_some(), "{body}");
    assert!(body["readable"].get("unit").is_none(), "{body}");
}
