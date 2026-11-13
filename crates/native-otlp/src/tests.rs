#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{
    credentials::SecretValue,
    testing::{sample_log, sealed_chain},
};
use std::sync::atomic::Ordering;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn draft(endpoint: &str) -> SetupDraft {
    let mut settings = declaration().unwrap().initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint.into());
    settings
}

async fn simulator() -> (String, Arc<Control>, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let control = Arc::new(Control::default());
    tokio::spawn(simulate(
        listener,
        directory.path().join("receipts.jsonl"),
        control.clone(),
    ));
    (endpoint, control, directory)
}

fn receipts(directory: &tempfile::TempDir) -> Vec<u64> {
    std::fs::read_to_string(directory.path().join("receipts.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["sequence"]
                .as_u64()
                .unwrap()
        })
        .collect()
}

async fn opened(endpoint: &str) -> Native {
    let mut native = Native::default();
    native
        .open(
            sample_log(),
            draft(endpoint),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    native
}

#[tokio::test]
async fn settings_are_checked_before_connect() {
    let mut native = Native::default();
    for endpoint in ["http://127.0.0.1:4318", "https://otlp.example:4318/base/"] {
        assert!(native.validate(draft(endpoint)).await.is_ok(), "{endpoint}");
    }
    for endpoint in [
        "http://user:pass@host:4318",
        "ftp://host:21",
        "host:4318",
        "http://host:4318/?token=x",
    ] {
        assert!(
            native.validate(draft(endpoint)).await.is_err(),
            "{endpoint}"
        );
    }
    assert_eq!(
        target("https://otlp.example/base/").unwrap().as_str(),
        "https://otlp.example/base/v1/logs"
    );
    let mut reserved = draft("http://127.0.0.1:4318");
    reserved
        .values
        .insert("header_name".into(), "content-type".into());
    assert!(native.validate(reserved).await.is_err());
    // A header reference is never sent in plaintext beyond the machine.
    let mut remote = draft("http://otlp.example:4318");
    remote
        .values
        .insert("header_value".into(), "env:OTLP_TOKEN".into());
    assert!(native.validate(remote.clone()).await.is_err());
    remote
        .values
        .insert("endpoint".into(), "https://otlp.example:4318".into());
    assert!(native.validate(remote).await.is_ok());
}

#[test]
fn export_carries_bytes_identity_and_times_in_otlp_json() {
    let log = sample_log();
    let chain = sealed_chain(&log, 2);
    let layout = otlp::layout("").unwrap();
    let names = otlp::Names {
        layout: &layout,
        service: "plant",
        scope: &policy().unwrap().scope_name,
    };
    let body = otlp::export(&names, &log, &chain);
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let resource = &json["resourceLogs"][0];
    assert_eq!(
        resource["resource"]["attributes"][0],
        serde_json::json!({"key":"service.name","value":{"stringValue":"plant"}})
    );
    assert_eq!(resource["scopeLogs"][0]["scope"]["name"], "kyubi");
    let records = otlp::records(&body, "kyubi.sequence").unwrap();
    assert_eq!(
        records,
        chain
            .iter()
            .map(|e| (e.id().get(), e.to_bytes()))
            .collect::<Vec<_>>()
    );
    let first = &resource["scopeLogs"][0]["logRecords"][0];
    assert!(first["attributes"][1]["value"]["intValue"].is_string());
    for time in ["timeUnixNano", "observedTimeUnixNano"] {
        if let Some(value) = first.get(time) {
            assert!(value.as_str().unwrap().parse::<u64>().is_ok(), "{time}");
        }
    }
    let keys: Vec<_> = first["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|attribute| attribute["key"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        keys,
        ["kyubi.log", "kyubi.sequence", "kyubi.key", "kyubi.kind"]
    );
}

#[tokio::test]
async fn a_site_layout_renames_and_drops_attributes() {
    let log = sample_log();
    let chain = sealed_chain(&log, 2);
    let refused = [
        (
            "no-sequence.toml",
            "[[output]]\nname = \"plant.log\"\nfield = \"log\"\n",
            "drops field sequence",
        ),
        (
            "resource.toml",
            "[[output]]\nname = \"service.name\"\nfield = \"sequence\"\n",
            "resource attribute",
        ),
        (
            "body.toml",
            "[[output]]\nname = \"a\"\nfield = \"sequence\"\n[[output]]\nname = \"b\"\nfield = \"evidence\"\n",
            "cannot be written",
        ),
    ];
    let mut documents = vec![(
        "site.toml",
        "[[output]]\nname = \"plant.position\"\nfield = \"sequence\"\n[[output]]\nname = \"plant.channel\"\nfield = \"key\"\n",
    )];
    documents.extend(refused.iter().map(|(key, text, _)| (*key, *text)));
    // The site's documents reach the package as reviewed package data, in a child run.
    if !kyubi_sink_layout::testing::with_documents(
        "tests::a_site_layout_renames_and_drops_attributes",
        &documents,
    ) {
        let mut settings = draft("http://127.0.0.1:4318");
        settings.values.insert("layout".into(), "site.toml".into());
        let missing = Native::default().validate(settings).await.unwrap_err();
        assert!(
            missing
                .to_string()
                .contains("not in this package's reviewed data"),
            "{missing}"
        );
        return;
    }
    let layout = otlp::layout("site.toml").unwrap();
    let names = otlp::Names {
        layout: &layout,
        service: "plant",
        scope: "site-scope",
    };
    let body = otlp::export(&names, &log, &chain);
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let scope = &json["resourceLogs"][0]["scopeLogs"][0];
    assert_eq!(scope["scope"]["name"], "site-scope");
    let keys: Vec<_> = scope["logRecords"][1]["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|attribute| attribute["key"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(keys, ["plant.position", "plant.channel"]);
    assert_eq!(otlp::records(&body, "plant.position").unwrap()[1].0, 2);
    // A layout without the sequence, or naming the resource's attribute, is refused.
    for (key, _, cause) in refused {
        let mut settings = draft("http://127.0.0.1:4318");
        settings.values.insert("layout".into(), key.into());
        let refused = Native::default().validate(settings).await.unwrap_err();
        assert!(refused.to_string().contains(cause), "{refused}");
    }
}

#[tokio::test]
async fn replays_are_confirmed_in_order_and_version_is_not_announced() {
    let (endpoint, _, directory) = simulator().await;
    let chain = sealed_chain(&sample_log(), 5);
    let mut native = opened(&endpoint).await;
    assert_eq!(
        native.peer_versions(),
        vec![PeerVersion {
            label: "OTLP/HTTP".into(),
            version: None
        }]
    );
    assert!(
        compatibility()
            .unwrap()
            .check_peer(&native.peer_versions())
            .is_ok()
    );
    assert_eq!(native.deliver(chain[..3].to_vec()).await.unwrap().get(), 3);
    native.close().await.unwrap();
    let mut native = opened(&endpoint).await;
    assert_eq!(native.deliver(chain[2..].to_vec()).await.unwrap().get(), 5);
    native.maintain().await.unwrap();
    // A replay after a lost reply is stored again, byte for byte.
    assert_eq!(receipts(&directory), vec![1, 2, 3, 3, 4, 5]);
}

#[tokio::test]
async fn non_success_replies_are_refusals_that_name_the_status() {
    let (endpoint, control, directory) = simulator().await;
    let chain = sealed_chain(&sample_log(), 2);
    let mut native = opened(&endpoint).await;
    control.answer(Answer::Busy);
    let error = native.deliver(chain.clone()).await.unwrap_err().to_string();
    assert!(
        error.contains("HTTP 503") && error.contains("retry after 1"),
        "{error}"
    );
    control.answer(Answer::Refuse);
    let error = native.deliver(chain.clone()).await.unwrap_err().to_string();
    assert!(
        error.contains("HTTP 400") && error.contains("receiver refused the export"),
        "{error}"
    );
    let mut missing = Native::default();
    missing
        .open(
            sample_log(),
            draft(&format!("{endpoint}/missing")),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    control.answer(Answer::Store);
    let error = missing
        .deliver(chain.clone())
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("HTTP 404"), "{error}");
    assert!(receipts(&directory).is_empty());
    assert_eq!(native.deliver(chain).await.unwrap().get(), 2);
}

#[tokio::test]
async fn partial_success_is_not_delivery() {
    let (endpoint, control, directory) = simulator().await;
    let chain = sealed_chain(&sample_log(), 1);
    let mut native = opened(&endpoint).await;
    control.answer(Answer::Partial);
    let error = native.deliver(chain.clone()).await.unwrap_err().to_string();
    assert!(
        error.contains("rejected 1 of") && error.contains("simulated rejection"),
        "{error}"
    );
    assert!(receipts(&directory).is_empty());
    // A larger request reports which records it covered; the accepted ones are stored.
    let session = native.session.as_ref().unwrap();
    let chain = sealed_chain(&sample_log(), 3);
    let error = session.export(&chain).await.unwrap_err().to_string();
    assert!(error.contains(":1..=3"), "{error}");
    assert_eq!(receipts(&directory), vec![1, 2]);
}

#[tokio::test]
async fn withheld_replies_time_out_without_success() {
    let (endpoint, control, directory) = simulator().await;
    let chain = sealed_chain(&sample_log(), 2);
    let mut native = opened(&endpoint).await;
    control.available.store(false, Ordering::Release);
    native.confirm_within = Duration::from_millis(150);
    assert!(matches!(
        native.deliver(chain.clone()).await,
        Err(Error::Timeout)
    ));
    assert!(receipts(&directory).is_empty());
}

#[tokio::test]
async fn unreadable_success_bodies_are_not_confirmation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = vec![0; 65536];
        let _ = socket.read(&mut buffer).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nnot json!")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
    });
    let mut native = opened(&endpoint).await;
    let error = native
        .deliver(sealed_chain(&sample_log(), 1))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("not JSON"), "{error}");
    server.abort();
}

#[tokio::test]
async fn header_reference_reaches_only_the_wire() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut seen = Vec::new();
        let mut buffer = vec![0; 65536];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let read = socket.read(&mut buffer).await.unwrap();
            seen.extend_from_slice(&buffer[..read]);
        }
        let reply = br#"{"code":16,"message":"bad key Bearer PRIVATE-CREDENTIAL-CANARY"}"#;
        let head = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\n\r\n",
            reply.len()
        );
        socket.write_all(head.as_bytes()).await.unwrap();
        socket.write_all(reply).await.unwrap();
        String::from_utf8_lossy(&seen).into_owned()
    });
    let secret = SecretValue::new(
        "Bearer PRIVATE-CREDENTIAL-CANARY".into(),
        std::num::NonZeroUsize::MIN.saturating_add(64),
    )
    .unwrap();
    let mut credentials = CredentialValues::new();
    credentials.insert("header_value".into(), secret);
    let mut settings = draft(&endpoint);
    let mut native = Native::default();
    // Credentials without the matching reference field are refused.
    assert!(
        native
            .open(sample_log(), settings.clone(), vec![], credentials.clone())
            .await
            .is_err()
    );
    settings
        .values
        .insert("header_value".into(), "env:OTLP_TOKEN".into());
    native
        .open(sample_log(), settings, vec![], credentials)
        .await
        .unwrap();
    let error = native
        .deliver(sealed_chain(&sample_log(), 1))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("HTTP 401") && error.contains("[redacted]"),
        "{error}"
    );
    assert!(!error.contains("CANARY"), "{error}");
    let request = server.await.unwrap();
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer private-credential-canary"),
        "{request}"
    );
}
