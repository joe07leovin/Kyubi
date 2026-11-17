//! A new private fixture package installs and runs without any engine registration.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{
    LogId, SeqId,
    adapter::{EntryPoint, PackageRepository},
    adapter_sink::DeliveryPolicy,
    connection_setup::{SetupAdapter, SetupDraft, SetupField, SetupValueKind},
    credentials::{CredentialValues, SecretValue},
};
use kyubi_sink_process::{
    Configuration, Delivery, DeliveryFactory, Error, Host,
    conformance::{self, Fixture, RecordedDelivery},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
};
const SCRIPT: &str = include_str!("../../../testdata/sink_fixture.py");
struct Installed {
    directory: tempfile::TempDir,
    host: Host,
    policy: DeliveryPolicy,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}
impl Installed {
    fn new() -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let package = root.join("candidate");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("fixture.py"), SCRIPT).unwrap();
        let mut policy: DeliveryPolicy =
            toml::from_str(include_str!("../../../config/sink-process-defaults.toml")).unwrap();
        policy.batch_records = 2.try_into().unwrap();
        let setup = SetupAdapter {
            device_identity: Vec::new(),
            id: "unregistered-fixture".into(),
            label: "Unregistered fixture".into(),
            description: "Private process qualification".into(),
            fields: vec![SetupField {
                id: "token".into(),
                label: "Token reference".into(),
                help: "Private fixture reference".into(),
                required: true,
                max_bytes: 1024.try_into().unwrap(),
                kind: SetupValueKind::Reference,
                default: None,
            }],
            actions: vec![],
        };
        let mut manifest = kyubi_sink_process::package::manifest(
            kyubi_sink_process::package::NativeArtifact {
                file: kyubi_core::adapter::PackageFile {
                    path: "fixture.py".into(),
                    sha256: kyubi_core::Hash32::from_bytes(
                        Sha256::digest(SCRIPT.as_bytes()).into(),
                    )
                    .to_string(),
                    bytes: SCRIPT.len() as u64,
                },
                version: env!("CARGO_PKG_VERSION").into(),
            },
            setup,
            policy.clone(),
            toml::from_str(
                "values_per_second=1\nwarmup_ms=1\nmeasurement_ms=1\nconditions='fixture'",
            )
            .unwrap(),
            vec![kyubi_core::credentials::CredentialDeclaration {
                field: "token".into(),
                purpose: kyubi_core::credentials::CredentialPurpose::Token,
                value_max_bytes: 1024.try_into().unwrap(),
            }],
            vec!["fixture-delivery".into()],
            Default::default(),
        )
        .unwrap();
        manifest.platforms = vec!["portable".into()];
        manifest.entry = EntryPoint::Runtime {
            runtime: "python-fixture".into(),
            artifact: "fixture.py".into(),
            arguments: vec![],
        };
        std::fs::write(
            package.join("adapter.toml"),
            toml::to_string(&manifest).unwrap(),
        )
        .unwrap();
        let limits = kyubi_config::bootstrap_policy().unwrap().packages;
        let mut repository =
            kyubi_config::packages::DirectoryPackages::in_state(&root.join("state"), limits)
                .unwrap();
        let review = repository.review(package.to_str().unwrap()).unwrap();
        let installed = repository
            .install(package.to_str().unwrap(), &review.review)
            .unwrap();
        assert_eq!(repository.installed().unwrap().len(), 1);
        let artifact = repository
            .artifacts()
            .unwrap()
            .into_iter()
            .find(|(p, _)| p.digest == installed.digest)
            .unwrap()
            .1;
        let executable = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap().into();
        let credentials = CredentialValues::from([(
            "token".into(),
            SecretValue::new("PRIVATE-CREDENTIAL-CANARY".into(), 1024.try_into().unwrap()).unwrap(),
        )]);
        let process = kyubi_process::ProcessSpec {
            executable,
            arguments: vec![artifact.into_os_string()],
            environment: BTreeMap::from([(
                "BLOCK_FILE".into(),
                root.join("block").into_os_string(),
            )]),
        };
        let host = Host::new(
            Configuration {
                package: installed,
                process,
                policy: policy.clone(),
                settings: SetupDraft {
                    adapter: manifest.id,
                    values: BTreeMap::from([("token".into(), "fixture:token".into())]),
                },
                mappings: conformance::mappings(),
                credentials,
            },
            &policy,
            Arc::new(kyubi_process::Admission::new(4.try_into().unwrap()).unwrap()),
        )
        .unwrap();
        Arc::new(Self {
            directory,
            host,
            policy,
            confirmed: Arc::default(),
        })
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        Ok(Box::new(RecordedDelivery::new(
            self.host.open(log).await?,
            self.policy.clone(),
            self.confirmed.clone(),
        )))
    }
}
impl Fixture for Installed {
    fn policy(&self) -> DeliveryPolicy {
        self.policy.clone()
    }
    fn available(&self, available: bool) {
        let path = self.directory.path().join("block");
        if available {
            let _ = std::fs::remove_file(path);
        } else {
            std::fs::write(path, b"hold confirmations").unwrap();
        }
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
}
#[tokio::test]
async fn unregistered_installed_package_delivery_contract() {
    let first = Installed::new();
    first.host.validate().await.unwrap();
    conformance::contract(first, Installed::new(), Installed::new()).await;
}

#[tokio::test]
async fn legacy_package_skips_only_context_and_preserves_the_host_position() {
    let fixture = Installed::new();
    let log = kyubi_core::testing::sample_log();
    let evidence = kyubi_core::testing::context::evidence();
    let mut session = fixture.host.open(&log).await.unwrap();
    for chunk in evidence.chunks(fixture.policy.batch_records.get()) {
        let through = session
            .deliver(chunk.iter().map(kyubi_core::Envelope::to_bytes).collect())
            .await
            .unwrap();
        assert_eq!(through, chunk.last().unwrap().id());
    }
    session.close().await.unwrap();
}

#[tokio::test]
async fn shared_context_scenario_leaves_an_undeclared_destination_alone() {
    let fixture = Installed::new();
    let evidence = conformance::context_contract(fixture.as_ref(), &fixture.policy).await;
    assert_eq!(evidence.len(), 5);
}

#[tokio::test]
async fn undeclared_package_never_opens_or_receives_rules_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = Installed::new();
    let mut log = kyubi_core::testing::sample_log();
    log.kind = kyubi_core::LogKind::Rules;
    assert!(
        matches!(fixture.host.open(&log).await, Err(Error::Detail(cause)) if cause.contains("rules capability"))
    );
    let record = kyubi_core::rules::RulesRecord::Tick(kyubi_core::rules::Tick {
        event_time: 0,
        positions: vec![],
    })
    .into_record()?;
    let envelope = kyubi_core::Chain::new(log).append(record)?;
    let mut raw = fixture
        .host
        .open(&kyubi_core::testing::sample_log())
        .await?;
    assert!(
        matches!(raw.deliver(vec![envelope.to_bytes()]).await, Err(Error::Detail(cause)) if cause.contains("rules capability"))
    );
    raw.close().await?;
    Ok(())
}
