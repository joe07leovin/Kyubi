//! Replace simulator/point/settings; keep the shared suite and negative peer check.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter_capabilities::{BrowseFactory, SourceDefinition},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use tokio::net::TcpListener;

#[tokio::test(flavor = "multi_thread")]
async fn copied_source_passes_unchanged_suite_and_refuses_incompatible_peer() {
    let Fixture {
        _directory,
        installation,
        mut definition,
        server,
    } = fixture().await;
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let fixture_policy = template_source::policy().unwrap();
    let mut replay = definition.clone();
    replay
        .connection
        .settings
        .values
        .insert("replay".into(), "true".into());
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"template-source-fixture","definition":definition,"replay":replay,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
    server.abort();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    definition.connection.settings.values.insert(
        "endpoint".into(),
        listener.local_addr().unwrap().to_string(),
    );
    let server = tokio::spawn(template_source::simulate(
        listener,
        fixture_policy.unsupported_version.clone(),
    ));
    let factory = conformance::installed_factory(
        installation.state,
        kyubi_core::EdgeId::new("template-source-fixture").unwrap(),
        policy,
    );
    let error = BrowseFactory::browse(&factory, &definition)
        .await
        .err()
        .expect("incompatible peer must not connect")
        .to_string();
    assert!(
        error.contains(&fixture_policy.unsupported_version),
        "{error}"
    );
    assert!(error.contains(&fixture_policy.fixture_version), "{error}");
    server.abort();
}

struct Fixture {
    _directory: tempfile::TempDir,
    installation: conformance::InstalledFixture,
    definition: SourceDefinition,
    server: tokio::task::JoinHandle<Result<(), String>>,
}
async fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_template-source")),
        template_source::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let fixture_policy = template_source::policy().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(template_source::simulate(
        listener,
        fixture_policy.fixture_version.clone(),
    ));
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint);
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = fixture_policy.poll_ms;
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: "copied-source".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![template_source::channel().unwrap()],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    Fixture {
        _directory: directory,
        installation,
        definition,
        server,
    }
}
struct Probe(String);
#[async_trait::async_trait]
impl conformance::ReplayProbe for Probe {
    async fn confirmed(&self) -> Result<Option<String>, String> {
        use futures_util::{SinkExt, StreamExt};
        use tokio_util::codec::{Framed, LinesCodec};
        let policy = template_source::policy()?;
        tokio::time::timeout(
            std::time::Duration::from_millis(policy.timeout_ms.get()),
            async {
                let socket = tokio::net::TcpStream::connect(&self.0)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut stream = Framed::new(
                    socket,
                    LinesCodec::new_with_max_length(policy.frame_bytes.get()),
                );
                stream
                    .next()
                    .await
                    .ok_or("Missing fixture greeting")?
                    .map_err(|e| e.to_string())?;
                stream
                    .send("confirmed".to_owned())
                    .await
                    .map_err(|e| e.to_string())?;
                let token = stream
                    .next()
                    .await
                    .ok_or("Missing fixture confirmation")?
                    .map_err(|e| e.to_string())?;
                Ok((token != "0").then_some(token))
            },
        )
        .await
        .map_err(|_| "Fixture probe timed out")?
    }
}
#[tokio::test(flavor = "multi_thread")]
async fn kill_before_seal_and_restart_after_seal_never_skip_or_repeat() {
    use kyubi_core::{EdgeId, LogId};
    let Fixture {
        _directory,
        installation,
        mut definition,
        server,
    } = fixture().await;
    definition
        .connection
        .settings
        .values
        .insert("replay".into(), "true".into());
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let log = LogId::raw(EdgeId::new("queue-fixture").unwrap());
    let context = conformance::reference_context(&definition, log.clone());
    let storage = tempfile::tempdir().unwrap();
    let config = kyubi_wal::WalConfig::builder(
        storage.path(),
        log,
        kyubi_wal::LogMode::Sealing,
        context.alarms.clone(),
    )
    .policy(policy.storage)
    .build()
    .unwrap();
    let mut wal = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(config)
        .await
        .unwrap();
    let factory = conformance::installed_factory(
        installation.state,
        EdgeId::new("queue-fixture").unwrap(),
        policy,
    );
    let probe = std::sync::Arc::new(Probe(
        definition.connection.settings.values["endpoint"].clone(),
    ));
    let deadline = conformance::case_document()["deadline_ms"]
        .as_u64()
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_millis(deadline),
        conformance::exercise_replay(&factory, &definition, context, &mut wal, Some(probe)),
    )
    .await
    .unwrap()
    .unwrap();
    wal.close().await.unwrap();
    server.abort();
}
