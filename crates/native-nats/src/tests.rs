#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{
    credentials::SecretValue,
    testing::{sample_log, sealed_chain},
};
use std::sync::atomic::Ordering;

fn draft(endpoint: &str) -> SetupDraft {
    let mut settings = declaration().unwrap().initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint.into());
    settings.values.insert("subject".into(), "evidence".into());
    settings
}

async fn simulator(available: bool) -> (String, Arc<AtomicBool>, tempfile::TempDir) {
    simulator_in(available, "").await
}

async fn simulator_in(
    available: bool,
    domain: &str,
) -> (String, Arc<AtomicBool>, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let available = Arc::new(AtomicBool::new(available));
    tokio::spawn(simulate_in(
        listener,
        directory.path().join("receipts.jsonl"),
        available.clone(),
        policy().unwrap().fixture_version,
        kyubi_nats_common::domain::Domain::parse(domain).unwrap(),
    ));
    (endpoint, available, directory)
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

#[tokio::test]
async fn settings_are_checked_before_connect() {
    let mut native = Native::default();
    assert!(native.validate(draft("127.0.0.1:4222")).await.is_ok());
    assert!(native.validate(draft("nats.example:4222")).await.is_ok());
    for endpoint in ["user:pass@host:4222", "nats://host:4222", "host", "host:0"] {
        assert!(
            native.validate(draft(endpoint)).await.is_err(),
            "{endpoint}"
        );
    }
    let mut wildcard = draft("127.0.0.1:4222");
    wildcard.values.insert("subject".into(), "plant.>".into());
    assert!(native.validate(wildcard).await.is_err());
    let mut stream = draft("127.0.0.1:4222");
    stream.values.insert("stream".into(), "a.b".into());
    assert!(native.validate(stream).await.is_err());
    for (domain, valid) in [("", true), ("hub", true), ("a.b", false), ("hub*", false)] {
        let mut settings = draft("127.0.0.1:4222");
        settings.values.insert("domain".into(), domain.into());
        assert_eq!(native.validate(settings).await.is_ok(), valid, "{domain}");
    }
    let mut password = draft("127.0.0.1:4222");
    password
        .values
        .insert("authentication".into(), "password".into());
    assert!(native.validate(password.clone()).await.is_err());
    password
        .values
        .insert("username".into(), "env:NATS_USER".into());
    password
        .values
        .insert("password".into(), "env:NATS_PASS".into());
    assert!(native.validate(password.clone()).await.is_ok());
    password
        .values
        .insert("token".into(), "env:NATS_TOKEN".into());
    assert!(native.validate(password).await.is_err());
}

#[tokio::test]
async fn replays_are_confirmed_once_and_in_order() {
    let (endpoint, _, directory) = simulator(true).await;
    let mut settings = draft(&endpoint);
    settings.values.insert("stream".into(), "evidence".into());
    let log = sample_log();
    let chain = sealed_chain(&log, 5);
    let mut native = Native::default();
    native
        .open(
            log.clone(),
            settings.clone(),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        native.peer_versions()[0].version.as_deref(),
        Some(policy().unwrap().fixture_version.as_str())
    );
    assert_eq!(native.deliver(chain[..3].to_vec()).await.unwrap().get(), 3);
    native.close().await.unwrap();
    // A reconnect replays from the saved position; the server deduplicates by message id.
    native
        .open(log, settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    assert_eq!(native.deliver(chain.clone()).await.unwrap().get(), 5);
    native.maintain().await.unwrap();
    assert_eq!(receipts(&directory), vec![1, 2, 3, 4, 5]);
}

#[tokio::test]
async fn refusals_name_their_cause_and_withheld_acks_time_out() {
    let (endpoint, available, directory) = simulator(true).await;
    let log = sample_log();
    let chain = sealed_chain(&log, 2);
    let mut unbound = draft(&endpoint);
    unbound.values.insert("subject".into(), "missing".into());
    let mut native = Native::default();
    native
        .open(log.clone(), unbound, vec![], CredentialValues::new())
        .await
        .unwrap();
    let error = native.deliver(chain.clone()).await.unwrap_err().to_string();
    assert!(error.contains("No responders"), "{error}");

    let mut wrong = draft(&endpoint);
    wrong.values.insert("stream".into(), "other".into());
    native
        .open(log.clone(), wrong, vec![], CredentialValues::new())
        .await
        .unwrap();
    let error = native.deliver(chain.clone()).await.unwrap_err().to_string();
    assert!(error.contains("expected stream does not match"), "{error}");
    assert!(receipts(&directory).is_empty());

    available.store(false, Ordering::Release);
    native
        .open(log, draft(&endpoint), vec![], CredentialValues::new())
        .await
        .unwrap();
    let pending =
        tokio::time::timeout(Duration::from_millis(200), native.deliver(chain.clone())).await;
    assert!(
        pending.is_err(),
        "no success while confirmations are withheld"
    );
    assert!(receipts(&directory).is_empty());
}

#[tokio::test]
async fn credentials_reach_only_the_wire_and_inline_mismatch_is_refused() {
    let (endpoint, _, _directory) = simulator(true).await;
    let mut settings = draft(&endpoint);
    let secret = |text: &str| {
        SecretValue::new(text.into(), std::num::NonZeroUsize::MIN.saturating_add(64)).unwrap()
    };
    let mut credentials = CredentialValues::new();
    credentials.insert("token".into(), secret("PRIVATE-CREDENTIAL-CANARY"));
    let mut native = Native::default();
    // Credentials without the matching authentication choice are refused.
    assert!(
        native
            .open(sample_log(), settings.clone(), vec![], credentials.clone())
            .await
            .is_err()
    );
    settings
        .values
        .insert("authentication".into(), "token".into());
    settings
        .values
        .insert("token".into(), "env:NATS_TOKEN".into());
    native
        .open(sample_log(), settings, vec![], credentials)
        .await
        .unwrap();
}

#[tokio::test]
async fn servers_without_jetstream_or_with_tls_are_refused() {
    for (info, expected) in [
        (
            r#"{"version":"2.10.22","headers":true,"max_payload":1048576}"#,
            "JetStream is not enabled",
        ),
        (
            r#"{"version":"2.10.22","headers":true,"jetstream":true,"tls_required":true}"#,
            "requires TLS",
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        let line = format!("INFO {info}\r\n");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(line.as_bytes()).await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        });
        let error = Native::default()
            .open(
                sample_log(),
                draft(&endpoint),
                vec![],
                CredentialValues::new(),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
        server.abort();
    }
}

#[tokio::test]
async fn the_client_name_is_setup_data() {
    assert_eq!(
        draft("127.0.0.1:4222")
            .values
            .get("client_name")
            .map(String::as_str),
        Some("kyubi")
    );
    for bad in ["", "line\nbreak"] {
        let mut settings = draft("127.0.0.1:4222");
        settings.values.insert("client_name".into(), bad.into());
        assert!(
            Native::default().validate(settings).await.is_err(),
            "{bad:?}"
        );
    }
    // The configured name is the one the server sees in CONNECT.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = socket.into_split();
        writer
            .write_all(b"INFO {\"version\":\"2.10.22\",\"headers\":true,\"jetstream\":true,\"max_payload\":1048576}\r\n")
            .await
            .unwrap();
        let mut line = String::new();
        tokio::io::BufReader::new(reader)
            .read_line(&mut line)
            .await
            .unwrap();
        line
    });
    let mut settings = draft(&endpoint);
    settings
        .values
        .insert("client_name".into(), "plant-7 evidence".into());
    let _ = tokio::time::timeout(
        Duration::from_secs(2),
        Native::default().open(sample_log(), settings, vec![], CredentialValues::new()),
    )
    .await;
    let connect = server.await.unwrap();
    let json: serde_json::Value =
        serde_json::from_str(connect.strip_prefix("CONNECT ").unwrap().trim()).unwrap();
    assert_eq!(json["name"], "plant-7 evidence");
}

#[tokio::test]
async fn behind_a_leaf_only_a_store_in_the_configured_domain_counts() {
    let log = sample_log();
    let chain = sealed_chain(&log, 3);
    let (endpoint, _, directory) = simulator_in(true, "hub").await;
    let with = |domain: &str| {
        let mut settings = draft(&endpoint);
        settings.values.insert("stream".into(), "evidence".into());
        settings.values.insert("domain".into(), domain.into());
        settings
    };
    let mut native = Native::default();
    // Another domain: the store happened, but not where the operator asked.
    native
        .open(log.clone(), with("leaf"), vec![], CredentialValues::new())
        .await
        .unwrap();
    let error = native.deliver(chain[..1].to_vec()).await.unwrap_err();
    assert!(
        error.to_string().contains("outside JetStream domain leaf"),
        "{error}"
    );
    // The configured domain: confirmed; the replay of the first message is a duplicate.
    native
        .open(log.clone(), with("hub"), vec![], CredentialValues::new())
        .await
        .unwrap();
    assert_eq!(native.deliver(chain.clone()).await.unwrap().get(), 3);
    // No domain configured: today's behaviour, any store counts.
    native
        .open(log.clone(), with(""), vec![], CredentialValues::new())
        .await
        .unwrap();
    assert_eq!(native.deliver(chain.clone()).await.unwrap().get(), 3);
    assert_eq!(receipts(&directory), vec![1, 2, 3]);

    // A domain configured against a server without one is refused, never confirmed.
    let (local, _, local_receipts) = simulator(true).await;
    let mut settings = draft(&local);
    settings.values.insert("domain".into(), "hub".into());
    native
        .open(log, settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    let error = native.deliver(chain).await.unwrap_err();
    assert!(
        error.to_string().contains("outside JetStream domain hub"),
        "{error}"
    );
    native.close().await.unwrap();
    // The local stream stored the first message before its acknowledgement was refused.
    assert_eq!(receipts(&local_receipts), vec![1]);
}

#[tokio::test]
async fn a_site_layout_renames_and_drops_headers() {
    const SITE: &str = "[[output]]\nname = \"Plant-Position\"\nfield = \"sequence\"\n[[output]]\nname = \"Plant-Channel\"\nfield = \"key\"\n";
    let refused = [
        (
            "nats-owned.toml",
            "[[output]]\nname = \"Nats-Msg-Id\"\nfield = \"log\"\n",
            "NATS server",
        ),
        (
            "twice.toml",
            "[[output]]\nname = \"A\"\nfield = \"log\"\n[[output]]\nname = \"A\"\nfield = \"key\"\n",
            "used twice",
        ),
        (
            "payload.toml",
            "[[output]]\nname = \"A\"\nfield = \"evidence\"\n",
            "cannot be written",
        ),
    ];
    let mut documents = vec![("site.toml", SITE)];
    documents.extend(refused.iter().map(|(key, text, _)| (*key, *text)));
    let log = sample_log();
    let chain = sealed_chain(&log, 2);
    let names = |layout: &Layout| -> Vec<String> {
        headers(layout, &log, &chain[0])
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    // The site's documents reach the package as reviewed package data, in a child run.
    if !kyubi_sink_layout::testing::with_documents(
        "tests::a_site_layout_renames_and_drops_headers",
        &documents,
    ) {
        assert_eq!(names(&layout("").unwrap()), ["Kyubi-Log", "Kyubi-Key"]);
        let mut settings = draft("127.0.0.1:4222");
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
    assert_eq!(names(&layout("").unwrap()), ["Kyubi-Log", "Kyubi-Key"]);
    let renamed = layout("site.toml").unwrap();
    assert_eq!(names(&renamed), ["Plant-Position", "Plant-Channel"]);
    assert_eq!(headers(&renamed, &log, &chain[1])[0].1, "2");
    // The renamed layout is used end to end; the stream still confirms every message.
    let (endpoint, _, receipts_dir) = simulator(true).await;
    let mut settings = draft(&endpoint);
    settings.values.insert("layout".into(), "site.toml".into());
    let mut native = Native::default();
    native
        .open(log.clone(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    assert_eq!(native.deliver(chain).await.unwrap().get(), 2);
    assert_eq!(receipts(&receipts_dir), vec![1, 2]);
    // Refused with its cause: a NATS-owned name, a duplicate, the payload as a header,
    // and a path instead of a document name.
    for (key, _, cause) in refused
        .iter()
        .copied()
        .chain([("/tmp/site.toml", "", "never a path")])
    {
        let mut settings = draft("127.0.0.1:4222");
        settings.values.insert("layout".into(), key.into());
        let refused = Native::default().validate(settings).await.unwrap_err();
        assert!(refused.to_string().contains(cause), "{refused}");
    }
}
