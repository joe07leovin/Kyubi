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
    settings
}

async fn simulator(available: bool) -> (String, Arc<AtomicBool>, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let available = Arc::new(AtomicBool::new(available));
    tokio::spawn(simulate(
        listener,
        directory.path().join("receipts.jsonl"),
        available.clone(),
        policy().unwrap().fixture_version,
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

fn secret(text: &str) -> SecretValue {
    SecretValue::new(text.into(), std::num::NonZeroUsize::MIN.saturating_add(64)).unwrap()
}

#[tokio::test]
async fn settings_are_checked_before_connect() {
    let mut native = Native::default();
    assert!(native.validate(draft("127.0.0.1:27017")).await.is_ok());
    assert!(native.validate(draft("mongo.example:27017")).await.is_ok());
    for endpoint in [
        "user:pass@host:27017",
        "mongodb://host:27017",
        "host",
        "host:0",
        "a:1,b:2",
    ] {
        assert!(
            native.validate(draft(endpoint)).await.is_err(),
            "{endpoint}"
        );
    }
    for (field, bad) in [
        ("database", "a.b"),
        ("database", "a b"),
        ("auth_source", "$x"),
        ("collection", "system.users"),
        ("collection", "a$b"),
        ("write_concern", "0"),
    ] {
        let mut settings = draft("127.0.0.1:27017");
        settings.values.insert(field.into(), bad.into());
        assert!(native.validate(settings).await.is_err(), "{field}={bad}");
    }
    let mut login = draft("127.0.0.1:27017");
    login
        .values
        .insert("authentication".into(), "scram-sha-256".into());
    assert!(native.validate(login.clone()).await.is_err());
    login
        .values
        .insert("username".into(), "env:MONGO_USER".into());
    login
        .values
        .insert("password".into(), "env:MONGO_PASS".into());
    assert!(native.validate(login).await.is_ok());
}

#[tokio::test]
async fn replays_are_recognised_as_stored_and_order_holds() {
    let (endpoint, _, directory) = simulator(true).await;
    let settings = draft(&endpoint);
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
    // A reconnect replays from the saved position: stored documents answer 11000 and
    // are read back and compared before the rest of the batch continues.
    native
        .open(log.clone(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    assert_eq!(native.deliver(chain.clone()).await.unwrap().get(), 5);
    native.maintain().await.unwrap();
    assert_eq!(receipts(&directory), vec![1, 2, 3, 4, 5]);
    let document = document(&layout("").unwrap(), &log, &chain[1]).unwrap();
    assert_eq!(document.str("_id"), Some(document_id(&log, 2).as_str()));
    assert_eq!(document.int("seq"), Some(2));
    assert_eq!(
        document.binary("evidence"),
        Some(chain[1].to_bytes().as_slice())
    );
}

#[tokio::test]
async fn a_different_document_under_the_same_id_is_refused() {
    let (endpoint, _, directory) = simulator(true).await;
    let log = sample_log();
    let chain = sealed_chain(&log, 3);
    let mut native = Native::default();
    native
        .open(
            log.clone(),
            draft(&endpoint),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    // Another writer stored record 2's id with other evidence (here: record 3's bytes).
    let mut foreign = document(&layout("").unwrap(), &log, &chain[1]).unwrap();
    foreign.0[5].1 = bson::Value::Binary(0, chain[2].to_bytes());
    let session = native.session.as_mut().unwrap();
    let reply = session
        .command(
            &Document::new()
                .with("insert", "evidence")
                .with("documents", vec![Value::Document(foreign)])
                .with("ordered", true)
                .with("$db", "kyubi"),
        )
        .await
        .unwrap();
    assert_eq!(reply.int("n"), Some(1));
    let error = native.deliver(chain.clone()).await.unwrap_err().to_string();
    assert!(error.contains("different document"), "{error}");
    // Record 1 was stored before the refusal; record 3 was never attempted.
    assert_eq!(receipts(&directory), vec![3, 1]);
}

#[tokio::test]
async fn withheld_replies_never_count_as_sent() {
    let (endpoint, available, directory) = simulator(false).await;
    let log = sample_log();
    let chain = sealed_chain(&log, 2);
    let mut native = Native::default();
    native
        .open(log, draft(&endpoint), vec![], CredentialValues::new())
        .await
        .unwrap();
    let pending =
        tokio::time::timeout(Duration::from_millis(200), native.deliver(chain.clone())).await;
    assert!(pending.is_err(), "no success while replies are withheld");
    assert!(receipts(&directory).is_empty());
    available.store(true, Ordering::Release);
}

#[tokio::test]
async fn scram_login_works_and_wrong_credentials_stay_private() {
    let (endpoint, _, _directory) = simulator(true).await;
    let fixture = policy().unwrap();
    let mut settings = draft(&endpoint);
    let mut native = Native::default();
    let mut credentials = CredentialValues::new();
    credentials.insert("username".into(), secret(&fixture.simulator_username));
    credentials.insert("password".into(), secret("PRIVATE-CREDENTIAL-CANARY"));
    // Credentials without the matching authentication choice are refused.
    assert!(
        native
            .open(sample_log(), settings.clone(), vec![], credentials.clone())
            .await
            .is_err()
    );
    settings
        .values
        .insert("authentication".into(), "scram-sha-256".into());
    settings
        .values
        .insert("username".into(), "env:MONGO_USER".into());
    settings
        .values
        .insert("password".into(), "env:MONGO_PASS".into());
    let error = native
        .open(sample_log(), settings.clone(), vec![], credentials.clone())
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("AuthenticationFailed"), "{error}");
    assert!(!error.contains("PRIVATE-CREDENTIAL-CANARY"));
    credentials.insert("password".into(), secret(&fixture.simulator_password));
    native
        .open(sample_log(), settings, vec![], credentials)
        .await
        .unwrap();
    let chain = sealed_chain(&sample_log(), 1);
    assert_eq!(native.deliver(chain).await.unwrap().get(), 1);
}

#[tokio::test]
async fn write_concern_errors_and_secondaries_are_refused() {
    // A scripted server: the handshake, buildInfo, then one insert reply.
    async fn scripted(hello: Document, insert: Document) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut reader = BufReader::new(reader);
            let replies = [
                hello,
                Document::new().with("version", "7.0.14").with("ok", 1.0),
                insert,
            ];
            for reply in replies {
                let message = wire::read(&mut reader, 1 << 24, 32).await.unwrap();
                let bytes = match message.body {
                    wire::Body::Query(..) => wire::reply(1, message.request_id, &reply),
                    _ => wire::msg(1, message.request_id, &reply),
                }
                .unwrap();
                writer.write_all(&bytes).await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        });
        endpoint
    }
    let primary = Document::new()
        .with("ismaster", true)
        .with("maxWireVersion", 21_i32)
        .with("ok", 1.0);
    let endpoint = scripted(
        primary.clone(),
        Document::new()
            .with("n", 2_i32)
            .with(
                "writeConcernError",
                Document::new()
                    .with("code", 64_i32)
                    .with("codeName", "WriteConcernFailed")
                    .with("errmsg", "waiting for replication timed out"),
            )
            .with("ok", 1.0),
    )
    .await;
    let mut native = Native::default();
    native
        .open(
            sample_log(),
            draft(&endpoint),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    let error = native
        .deliver(sealed_chain(&sample_log(), 2))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("WriteConcernFailed 64"), "{error}");

    let endpoint = scripted(
        primary.clone(),
        Document::new()
            .with("n", 0_i32)
            .with(
                "writeErrors",
                vec![Value::Document(
                    Document::new()
                        .with("index", 0_i32)
                        .with("code", 121_i32)
                        .with("errmsg", "Document failed validation"),
                )],
            )
            .with("ok", 1.0),
    )
    .await;
    native
        .open(
            sample_log(),
            draft(&endpoint),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    let error = native
        .deliver(sealed_chain(&sample_log(), 2))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("Document failed validation"), "{error}");
    assert!(error.contains(":1"), "{error}");

    let secondary = Document::new()
        .with("ismaster", false)
        .with("secondary", true)
        .with("maxWireVersion", 21_i32)
        .with("ok", 1.0);
    let endpoint = scripted(secondary, Document::new()).await;
    let error = native
        .open(
            sample_log(),
            draft(&endpoint),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("not a writable primary"), "{error}");
}

#[tokio::test]
async fn a_site_layout_renames_and_drops_document_fields() {
    let log = sample_log();
    let chain = sealed_chain(&log, 2);
    let names = |document: &Document| -> Vec<String> {
        document.0.iter().map(|(name, _)| name.clone()).collect()
    };
    let shipped = document(&layout("").unwrap(), &log, &chain[1]).unwrap();
    assert_eq!(
        names(&shipped),
        ["_id", "log", "seq", "key", "kind", "evidence"]
    );
    let refused = [
        (
            "no-evidence.toml",
            "[[output]]\nname = \"position\"\nfield = \"sequence\"\n",
            "drops field evidence",
        ),
        (
            "id.toml",
            "[[output]]\nname = \"_id\"\nfield = \"sequence\"\n[[output]]\nname = \"e\"\nfield = \"evidence\"\n",
            "document key",
        ),
        (
            "dot.toml",
            "[[output]]\nname = \"a.b\"\nfield = \"sequence\"\n[[output]]\nname = \"e\"\nfield = \"evidence\"\n",
            "contain a dot",
        ),
    ];
    let mut documents = vec![(
        "site.toml",
        "[[output]]\nname = \"position\"\nfield = \"sequence\"\n[[output]]\nname = \"sealed\"\nfield = \"evidence\"\n[[output]]\nname = \"observed_ms\"\nfield = \"observed_time\"\n",
    )];
    documents.extend(refused.iter().map(|(key, text, _)| (*key, *text)));
    // The site's documents reach the package as reviewed package data, in a child run.
    if !kyubi_sink_layout::testing::with_documents(
        "tests::a_site_layout_renames_and_drops_document_fields",
        &documents,
    ) {
        let mut settings = draft("127.0.0.1:27017");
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
    let renamed = document(&layout("site.toml").unwrap(), &log, &chain[1]).unwrap();
    assert_eq!(
        names(&renamed),
        ["_id", "position", "sealed", "observed_ms"]
    );
    assert_eq!(renamed.int("position"), Some(2));
    assert_eq!(
        renamed.binary("sealed"),
        Some(chain[1].to_bytes().as_slice())
    );
    // Refused with its cause: no evidence, the document key, a dotted path.
    for (key, _, cause) in refused {
        let mut settings = draft("127.0.0.1:27017");
        settings.values.insert("layout".into(), key.into());
        let refused = Native::default().validate(settings).await.unwrap_err();
        assert!(refused.to_string().contains(cause), "{refused}");
    }
}
