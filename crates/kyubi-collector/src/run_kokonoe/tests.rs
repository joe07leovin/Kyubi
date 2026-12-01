//! A package upgrade preserves the logical destination's confirmed prefix.
#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_adapter_contract::{
    adapter::{EntryPoint, PackageFile, PackageRepository as _},
    connection_setup::{SetupAdapter, SetupDraft, SetupField, SetupValueKind},
    installed_sources::{InstalledConnection, InstalledSources, RuntimeProfile, SourcePolicy},
};
use kyubi_core::{
    LogStore as _, SeqId,
    testing::{RecordingAlarms, sample_log, sample_records},
};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest, Sha256};

/// The owners the program passes, of the kinds this crate's tests can name.
fn owners() -> kyubi_core::KindOwners {
    Arc::new(
        kyubi_business::owners()
            .into_iter()
            .chain(kyubi_command_contract::owners())
            .chain(kyubi_context_contract::owners())
            .chain(kyubi_history_contract::owners())
            .chain(kyubi_adapter_contract::owners())
            .collect(),
    )
}

fn install(root: &Path, version: &str) -> InstalledConnection {
    install_with(root, version, false)
}

/// The file that, once it exists, moves the fixture's far side (version `version`) to a
/// version the package does not speak: its process ends, and opened again it is incompatible.
fn far_side_moved(root: &Path, version: &str) -> PathBuf {
    root.join(format!("far-side-moved-{version}"))
}

/// The file that, once it exists, lets every fixture's idle maintenance answer at once.
fn maintenance_released(root: &Path) -> PathBuf {
    root.join("maintenance-released")
}

/// The fixture package; with `token`, it declares one credential field its connection must
/// resolve, and the far-side version it speaks.
fn install_with(root: &Path, version: &str, token: bool) -> InstalledConnection {
    install_edited(root, version, token, |_| {})
}

/// [`install_with`], its manifest changed by `edit` before it is installed.
fn install_edited(
    root: &Path,
    version: &str,
    token: bool,
    edit: impl FnOnce(&mut kyubi_adapter_contract::adapter::AdapterManifest),
) -> InstalledConnection {
    let candidate = root.join(format!("candidate-{version}"));
    std::fs::create_dir(&candidate).unwrap();
    let moved = format!("{:?}", far_side_moved(root, version).to_str().unwrap());
    let released = format!("{:?}", maintenance_released(root).to_str().unwrap());
    let script = include_str!("../../../../testdata/sink_fixture.py")
        .replace(
            "        through=int.from_bytes",
            &format!("        if os.path.exists({moved}): sys.exit(1)\n        through=int.from_bytes"),
        )
        .replace(
            "    elif name=='open': result={'result':'opened'}",
            &format!("    elif name=='open': result={{'result':'opened'}}\n    elif name=='peer_versions': result={{'result':'peer_versions','versions':[{{'label':'far-side','version':'2' if os.path.exists({moved}) else '1'}}]}}"),
        )
        .replace(
        "        through=int.from_bytes",
        &format!(
            "        with open(os.path.join(os.environ[{:?}], 'delivered.txt'), 'a') as receipts:\n            receipts.write(''.join(str(int.from_bytes(bytes(e[:8]), 'big'))+'\\n' for e in op['envelopes']))\n        with open(os.path.join(os.environ[{0:?}], 'collector.txt'), 'w') as collector:\n            collector.write(os.environ[{1:?}])\n        through=int.from_bytes",
            kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV,
            kyubi_adapter_contract::adapter_source::COLLECTOR_ID_ENV,
        ),
    ).replace(
        "elif name=='maintain': result={'result':'maintained'}",
        &format!("elif name=='maintain':\n        waiting=os.path.join(os.environ[{:?}], 'maintaining')\n        open(waiting,'w').close()\n        while os.path.exists(waiting) and not os.path.exists({released}) and not os.path.exists({moved}): time.sleep(0.001)\n        if os.path.exists({moved}): sys.exit(1)\n        result={{'result':'maintained'}}", kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV),
    );
    std::fs::write(candidate.join("fixture.py"), &script).unwrap();
    let mut delivery: DeliveryPolicy =
        toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    delivery.batch_records = 2.try_into().unwrap();
    delivery.idle_ms = 1.try_into().unwrap();
    // A package with a credential waits longer for a confirmation than one without: a held
    // one that recovers raises how long shutdown waits.
    if !token {
        delivery.ack_timeout_ms = (delivery.ack_timeout_ms.get() / 2).try_into().unwrap();
    }
    let mut manifest = kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: PackageFile {
                path: "fixture.py".into(),
                sha256: kyubi_core::Hash32::from_bytes(Sha256::digest(script.as_bytes()).into())
                    .to_string(),
                bytes: script.len() as u64,
            },
            version: version.into(),
        },
        SetupAdapter {
            device_identity: Vec::new(),
            id: "upgrade-fixture".into(),
            label: "Upgrade fixture".into(),
            description: "Disposable delivery qualification".into(),
            fields: [SetupField {
                essential: None,
                draft: None,
                id: "endpoint".into(),
                label: "Endpoint".into(),
                help: "Disposable fixture endpoint".into(),
                required: true,
                max_bytes: 256.try_into().unwrap(),
                kind: SetupValueKind::Text,
                default: Some("fixture://destination".into()),
                apply: None,
            }]
            .into_iter()
            .chain(token.then(|| SetupField {
                essential: None,
                draft: None,
                id: "token".into(),
                label: "Token".into(),
                help: "Disposable fixture credential".into(),
                required: true,
                max_bytes: 256.try_into().unwrap(),
                kind: SetupValueKind::Reference,
                default: None,
                apply: None,
            }))
            .collect(),
            actions: vec![],
        },
        delivery,
        serde_json::from_str(include_str!("../../../../testdata/source-rating.json")).unwrap(),
        token
            .then(|| kyubi_credentials::CredentialDeclaration {
                field: "token".into(),
                purpose: kyubi_credentials::CredentialPurpose::Token,
                value_max_bytes: 256.try_into().unwrap(),
            })
            .into_iter()
            .collect(),
        vec!["fixture-delivery".into()],
        kyubi_adapter_contract::adapter_versions::Compatibility {
            speaks: token
                .then(|| kyubi_adapter_contract::adapter_versions::VersionRule {
                    label: "far-side".into(),
                    accepted: vec!["1".into()],
                    minimum: None,
                    maximum: None,
                })
                .into_iter()
                .collect(),
            serves: vec![],
            carries: vec![],
            upgrades_from: vec![],
        },
    )
    .unwrap();
    manifest.version = version.into();
    manifest.platforms = vec!["portable".into()];
    manifest.entry = EntryPoint::Runtime {
        runtime: "fixture-python".into(),
        artifact: "fixture.py".into(),
        arguments: vec![],
    };
    edit(&mut manifest);
    std::fs::write(
        candidate.join("adapter.toml"),
        toml::to_string(&manifest).unwrap(),
    )
    .unwrap();
    let mut repository = kyubi_config::packages::DirectoryPackages::in_state(
        &crate::state::dir(&root.join("channels.toml")),
        crate::settings::bootstrap().packages,
    )
    .unwrap();
    let review = repository.review(candidate.to_str().unwrap()).unwrap();
    let package = repository
        .install(candidate.to_str().unwrap(), &review.review)
        .unwrap();
    InstalledConnection {
        id: "destination".into(),
        resource: ResourceKind::Sink,
        adapter: manifest.id.clone(),
        version: version.into(),
        digest: package.digest,
        runtime: Some("fixture-python".into()),
        enabled: true,
        settings: SetupDraft {
            adapter: manifest.id,
            values: BTreeMap::from([("endpoint".into(), "fixture://destination".into())])
                .into_iter()
                .chain(token.then(|| ("token".into(), TOKEN.into())))
                .collect(),
        },
        channels: vec![],
        policy: toml::from_str::<SourcePolicy>(kyubi_config::installed_sources::DEFAULTS).unwrap(),
    }
}

/// The credential reference of the fixture package with a token.
const TOKEN: &str = "env:KYUBI_HELD_OUTPUT_FIXTURE_TOKEN";

/// Credentials a test stores and revokes while outputs run.
#[derive(Default)]
struct Stored(std::sync::Mutex<BTreeMap<String, String>>);
impl Stored {
    fn store(&self, reference: &str) {
        self.0
            .lock()
            .unwrap()
            .insert(reference.into(), "fixture-secret".into());
    }
    fn revoke(&self, reference: &str) {
        self.0.lock().unwrap().remove(reference);
    }
}
impl CredentialProvider for Stored {
    fn resolve(
        &self,
        reference: &str,
        limit: std::num::NonZeroUsize,
    ) -> Result<kyubi_credentials::SecretValue, kyubi_credentials::CredentialError> {
        let value = self
            .0
            .lock()
            .unwrap()
            .get(reference)
            .cloned()
            .ok_or_else(|| kyubi_credentials::CredentialError::Resolution {
                reference: reference.into(),
                reason: Box::new(kyubi_credentials::CredentialError::Unavailable),
            })?;
        kyubi_credentials::SecretValue::new(value, limit)
    }
}

fn prepare(
    root: &Path,
    destination: InstalledConnection,
    runtime: &RuntimeProfile,
) -> (Prepared, PathBuf, Arc<crate::ops_metrics::Metrics>) {
    let path = root.join("channels.toml");
    let mut channels = Channels::load(&path).unwrap();
    channels.installed = InstalledSources {
        connections: vec![destination.clone()],
        runtimes: vec![runtime.clone()],
        submitted: String::new(),
    };
    let policy = crate::settings::bootstrap();
    let launches = kyubi_config::installed_sources::resolve_all(
        &crate::state::dir(&path),
        &channels.installed,
        policy.packages,
        policy.packages.executable_bytes,
    )
    .unwrap();
    let outer = kyubi_process::fingerprint_directory(
        &root.join("delivery/packages"),
        &namespace(&launches[0]).unwrap(),
    )
    .unwrap();
    let receipt = kyubi_process::fingerprint_directory(&outer, &sample_log().genesis().to_string())
        .unwrap()
        .join("delivered.txt");
    let metrics = Arc::new(crate::ops_metrics::Metrics::new(
        crate::engine_ports::system_clock(),
    ));
    let prepared = Pinned::capture(
        &vec![destination],
        &channels,
        &[],
        &sample_log().edge,
        &path,
        &owners(),
    )
    .unwrap()
    .with_positions(root.join("delivery"))
    .with_credentials(Arc::new(
        kyubi_security::credentials::Resolver::environment(),
    ))
    .unwrap()
    .observed(metrics.clone())
    .build()
    .unwrap();
    (prepared, receipt, metrics)
}

async fn deliver(
    prepared: Prepared,
    reader: &dyn LogReplaySource,
    metrics: &crate::ops_metrics::Metrics,
    through: SeqId,
    receipt: &Path,
) {
    let waiting = receipt.parent().unwrap().join("maintaining");
    let tasks = KokonoeTasks::spawn(prepared, reader);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if metrics
                .faces()
                .iter()
                .any(|(id, sample)| id == "destination" && sample.acknowledged == Some(through))
                && waiting.exists()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // Stop while a real pipe exchange is blocked, then allow its reply.
    let mut finish = Box::pin(tasks.finish());
    std::future::poll_fn(|cx| {
        assert!(std::future::Future::poll(finish.as_mut(), cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    tokio::task::yield_now().await;
    std::fs::remove_file(waiting).unwrap();
    let reports = tokio::time::timeout(Duration::from_secs(10), finish)
        .await
        .unwrap();
    assert_eq!(reports.len(), 1);
    let report = reports[0].1.as_ref().unwrap();
    assert!(report.drained && report.offline_acked);
    assert_eq!(report.position, Some(through));
}

async fn upgrade(root: &Path) {
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='upgrade-fixture'\nstate_dir={:?}\n",
            root.join("state")
        ),
    )
    .unwrap();
    let executable = PathBuf::from(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap());
    let runtime = RuntimeProfile {
        id: "fixture-python".into(),
        sha256: kyubi_config::installed_sources::fingerprint(
            &executable,
            crate::settings::bootstrap().packages.executable_bytes,
        )
        .unwrap(),
        executable: executable.to_str().unwrap().into(),
        arguments: vec!["{artifact}".into()],
    };
    let config = WalConfig::builder(
        root.join("wal"),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::default()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();
    wal.append(sample_records(1..5)).await.unwrap();
    let first = install(root, "1.0.0");
    let (prepared, old_receipt, metrics) = prepare(root, first.clone(), &runtime);
    deliver(
        prepared,
        &wal.reader(),
        &metrics,
        SeqId::new(4).unwrap(),
        &old_receipt,
    )
    .await;
    // The destination names the collector chosen at start (here not the file's `[edge] id`).
    assert_ne!(sample_log().edge.as_str(), "upgrade-fixture");
    assert_eq!(
        std::fs::read_to_string(old_receipt.with_file_name("collector.txt")).unwrap(),
        sample_log().edge.as_str()
    );
    wal.append(sample_records(5..7)).await.unwrap();
    let upgraded = install(root, "2.0.0");
    assert_ne!(upgraded.digest, first.digest);
    let (prepared, new_receipt, metrics) = prepare(root, upgraded, &runtime);
    assert_ne!(
        old_receipt, new_receipt,
        "package-owned state remains pin-specific"
    );
    deliver(
        prepared,
        &wal.reader(),
        &metrics,
        SeqId::new(6).unwrap(),
        &new_receipt,
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(old_receipt)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["1", "2", "3", "4"]
    );
    assert_eq!(
        std::fs::read_to_string(new_receipt)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["5", "6"]
    );
    let positions = kyubi_sink_process::FilePositions::new(root.join("delivery/positions"));
    assert_eq!(
        positions.load("destination", wal.reader().log()).unwrap(),
        Some(SeqId::new(6).unwrap())
    );
    wal.close().await.unwrap();
}

#[tokio::test]
async fn upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix() {
    let root = tempfile::tempdir().unwrap();
    upgrade(root.path()).await;
}

#[tokio::test]
async fn collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='fixture'\nstate_dir={:?}\n",
            root.path().join("state")
        ),
    )
    .unwrap();
    let executable = PathBuf::from(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap());
    let runtime = RuntimeProfile {
        id: "fixture-python".into(),
        sha256: kyubi_config::installed_sources::fingerprint(
            &executable,
            crate::settings::bootstrap().packages.executable_bytes,
        )
        .unwrap(),
        executable: executable.to_str().unwrap().into(),
        arguments: vec!["{artifact}".into()],
    };
    let faults = kyubi_wal::testing::FaultyStorage::new();
    // A file system the storage check trusts on every platform (ntfs only on Windows).
    faults.set_filesystem("ext4");
    let config = WalConfig::builder(
        root.path().join("wal"),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::default()),
    )
    .storage(Arc::new(faults.clone()))
    .acked_every_batches(u32::MAX)
    .acked_interval(Duration::from_secs(3600))
    .clock(Arc::new(|| kyubi_core::TimestampMs::new(1)))
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();
    let destination = install(root.path(), "1.0.0");
    let (prepared, receipt, metrics) = prepare(root.path(), destination, &runtime);
    // Reproduce the former binding on the same disk. Without an ACKED update,
    // its view deterministically stays empty, regardless of waiting or timing.
    let detached = crate::log_view::open_with_policy(
        wal.reader().directory(),
        crate::settings::bootstrap().storage,
        &Default::default(),
    )
    .unwrap();
    let former = detached.reader();
    let before = faults.ops().len();
    let tasks = KokonoeTasks::from_writer(prepared, &wal);
    assert_eq!(
        faults.ops().len(),
        before,
        "delivery must not reopen and verify the log"
    );
    // Stall only the idle fixture. Grow the same segment after delivery started,
    // and let the real package consume the new batches with ACKED still absent.
    let waiting = receipt.parent().unwrap().join("maintaining");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !waiting.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let mut through = 0;
    for _ in 0..4 {
        let end = through + 32;
        wal.append(sample_records(through + 1..end + 1))
            .await
            .unwrap();
        assert_eq!(wal.reader().acked_head().unwrap(), None);
        assert_eq!(former.checked_head().unwrap(), None);
        std::fs::remove_file(&waiting).unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while !metrics
                .faces()
                .iter()
                .any(|(_, sample)| sample.acknowledged == SeqId::new(end).ok())
                || !waiting.exists()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|error| {
            panic!(
                "delivery wait {error}: {:?}; receipt {:?}",
                metrics.faces(),
                std::fs::read_to_string(&receipt)
            )
        });
        through = end;
    }
    let mut finish = Box::pin(tasks.finish());
    std::future::poll_fn(|cx| {
        assert!(std::future::Future::poll(finish.as_mut(), cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    std::fs::remove_file(waiting).unwrap();
    assert!(finish.await[0].1.as_ref().unwrap().drained);
    let delivered = std::fs::read_to_string(receipt)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(
        delivered,
        (1..=through).map(|id| id.to_string()).collect::<Vec<_>>()
    );
    wal.record_acked_head().await.unwrap();
    assert_eq!(former.checked_head().unwrap().unwrap().id().get(), through);
    wal.close().await.unwrap();
}

#[tokio::test]
async fn destination_starts_and_resumes_beyond_windows_legacy_path_limit() {
    let temp = tempfile::tempdir().unwrap();
    let mut root = temp.path().to_owned();
    while root.as_os_str().len() <= 260 {
        root = root.join("disposable-deep-destination-fixture");
    }
    std::fs::create_dir_all(&root).unwrap();
    upgrade(&root).await;
}

#[test]
fn delivery_start_up_refuses_a_stored_mapping_it_cannot_read() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='upgrade-fixture'\nstate_dir={:?}\n",
            root.path().join("state")
        ),
    )
    .unwrap();
    let channels = Channels::load(&path).unwrap();
    let capture = || {
        Pinned::capture(
            &vec![],
            &channels,
            &[],
            &sample_log().edge,
            &path,
            &owners(),
        )
    };
    // No stored mapping at all still starts, with none.
    assert!(capture().unwrap().mappings.is_empty());
    let store = crate::state::store(&path);
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(&store, "not a mapping\n\u{0}\u{1}").unwrap();
    let err = capture()
        .err()
        .expect("an unreadable mapping must stop start-up");
    assert!(format!("{err:#}").contains("cannot be read"), "{err:#}");
}

/// The fixture runtime: the Python the tests name.
fn fixture_runtime() -> RuntimeProfile {
    let executable = PathBuf::from(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap());
    RuntimeProfile {
        id: "fixture-python".into(),
        sha256: kyubi_config::installed_sources::fingerprint(
            &executable,
            crate::settings::bootstrap().packages.executable_bytes,
        )
        .unwrap(),
        executable: executable.to_str().unwrap().into(),
        arguments: vec!["{artifact}".into()],
    }
}

/// Wait until `done`, or fail with `what` and what the faces show.
async fn until(metrics: &crate::ops_metrics::Metrics, what: &str, mut done: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "{what}: {:?}", metrics.faces());
}

/// One output that cannot be prepared is held with its own reason; the healthy one delivers,
/// reading is never stopped, and a held output starts on its own once its cause is gone, with
/// no restart (hole 41). Re-signed, recovered and held again, each output keeps one face,
/// joins the host's one memory budget and counts in how long shutdown waits.
#[tokio::test]
async fn an_output_that_cannot_be_prepared_is_held_and_the_others_deliver() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='held-fixture'\nstate_dir={:?}\n",
            root.join("state")
        ),
    )
    .unwrap();
    let runtime = fixture_runtime();
    let config = WalConfig::builder(
        root.join("wal"),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::default()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();
    wal.append(sample_records(1..5)).await.unwrap();

    let healthy = install(root, "1.0.0");
    let named = |id: &str| InstalledConnection {
        id: id.into(),
        ..healthy.clone()
    };
    let unknown = named("unknown-base");
    let other = named("other-version");
    let no_token = InstalledConnection {
        id: "no-token".into(),
        ..install_with(root, "1.1.0", true)
    };
    let delivery = root.join("delivery");
    let contracts = delivery.join(crate::output_contracts::FOLDER);
    std::fs::create_dir_all(&contracts).unwrap();
    let (library, _) = crate::output_contracts::library().unwrap();
    let schema = library.get("sql-context").unwrap();
    // A version of the edge schema this version of Kyubi does not have.
    let unknown_version = format!("sql-context@{}", schema.version + 1);
    for (output, base) in [
        ("unknown-base", "nosuch@1".to_owned()),
        ("other-version", unknown_version),
    ] {
        std::fs::write(
            contracts.join(format!("{output}.json")),
            serde_json::json!({"output": output, "version": 1, "base": base, "line": []})
                .to_string(),
        )
        .unwrap();
    }
    // Short waits so a held output checks again quickly in the test.
    std::fs::write(
        delivery.join(kyubi_config::installed_sinks::DESTINATION_HOST_FILE),
        kyubi_config::installed_sinks::DESTINATION_HOST
            .replace("wait_initial_ms = 1000", "wait_initial_ms = 20")
            .replace("wait_max_ms = 60000", "wait_max_ms = 50"),
    )
    .unwrap();

    let connections = vec![healthy.clone(), unknown, other, no_token];
    let mut channels = Channels::load(&path).unwrap();
    channels.installed = InstalledSources {
        connections: connections.clone(),
        runtimes: vec![runtime.clone()],
        submitted: String::new(),
    };
    let metrics = Arc::new(crate::ops_metrics::Metrics::new(
        crate::engine_ports::system_clock(),
    ));
    let credentials = Arc::new(Stored::default());
    let pinned = Pinned::capture(
        &connections,
        &channels,
        &[],
        &sample_log().edge,
        &path,
        &owners(),
    )
    .unwrap()
    .with_positions(delivery.clone())
    .with_credentials(credentials.clone())
    .unwrap()
    .observed(metrics.clone());
    let prepared = pinned
        .build()
        .expect("one output that cannot be prepared never stops the others");
    let shared = prepared.shared.clone();
    let slack = Duration::from_millis(pinned.policy.shutdown_slack_ms.get());
    let waits = |id: &str| {
        let launch = connections.iter().find(|c| c.id == id).unwrap();
        let package = kyubi_config::installed_sources::resolve_all(
            &crate::state::dir(&path),
            &InstalledSources {
                connections: vec![launch.clone()],
                runtimes: vec![runtime.clone()],
                submitted: String::new(),
            },
            crate::settings::bootstrap().packages,
            crate::settings::bootstrap().packages.executable_bytes,
        )
        .unwrap()
        .remove(0)
        .package;
        Duration::from_millis(package.manifest.sink.unwrap().policy.ack_timeout_ms.get()) + slack
    };
    assert_eq!(shared.bound(), waits("destination"));
    assert!(waits("no-token") > waits("destination"));
    let tasks = KokonoeTasks::spawn(prepared, &wal.reader());

    let face = |id: &str| {
        metrics
            .faces()
            .into_iter()
            .find(|(name, _)| name == id)
            .map(|(_, sample)| sample)
    };
    let held = |id: &str| {
        face(id)
            .filter(|sample| sample.state == Some("held"))
            .and_then(|s| s.diagnostic)
    };
    let delivered = |id: &str, through: u64| {
        face(id).is_some_and(|sample| sample.acknowledged == Some(SeqId::new(through).unwrap()))
    };
    until(
        &metrics,
        "the healthy output delivers and every other output shows why it is held",
        || {
            delivered("destination", 4)
                && held("unknown-base").is_some()
                && held("other-version").is_some()
                && held("no-token").is_some()
        },
    )
    .await;
    // In plain words, with the output's name; the versions stay in the program's log.
    assert_eq!(
        held("unknown-base").unwrap(),
        "unknown-base was signed on a form this version of Kyubi does not have: sign it again"
    );
    assert_eq!(
        held("other-version").unwrap(),
        "other-version was signed on a newer form: sign it again"
    );
    // The credential reference stays in the program's log.
    let no_token_reason = "no-token cannot reach its login: add it on the output's set-up page";
    assert_eq!(held("no-token").unwrap(), no_token_reason);

    // Re-signed on this version, without a restart: on its next check it starts and checks
    // its target against the contract (the fixture cannot describe its target, so it says so
    // and holds its batches; it is no longer held).
    let central = kyubi_output_mapping::Central::shipped().unwrap();
    let mut resigned =
        kyubi_output_mapping::Contract::propose("other-version", schema, &central, None);
    resigned.version = 2;
    kyubi_fs::save(
        &contracts.join("other-version.json"),
        &serde_json::to_vec(&resigned).unwrap(),
    )
    .unwrap();
    until(&metrics, "a re-signed output starts on its own", || {
        face("other-version").is_some_and(|sample| {
            sample.state != Some("held")
                && sample
                    .diagnostic
                    .as_deref()
                    .is_some_and(|d| d.contains("does not describe its target"))
        })
    })
    .await;

    // Its credential stored: it starts, delivers what it has not, on the face it was held on,
    // and shutdown now waits for its longer confirmation deadline.
    credentials.store(TOKEN);
    until(
        &metrics,
        "a held output starts once its credential is stored",
        || delivered("no-token", 4),
    )
    .await;
    assert_eq!(shared.bound(), waits("no-token"));
    let recovered = pinned
        .ready("no-token", &shared, None)
        .expect("its credential is stored");
    assert!(
        recovered.shares(&shared.memory),
        "a recovered output joins the host's one memory budget"
    );
    drop(recovered);

    // Its credential revoked and its far side moved: it ends, and checked again it is held
    // again, shown on the same face.
    credentials.revoke(TOKEN);
    std::fs::write(far_side_moved(root, "1.1.0"), "").unwrap();
    until(&metrics, "a recovered output held again shows held", || {
        held("no-token").as_deref() == Some(no_token_reason)
    })
    .await;
    assert!(
        delivered("destination", 4),
        "the healthy output is untouched"
    );

    // Asked to stop, every output stops cleanly, the held ones too.
    std::fs::write(maintenance_released(root), "").unwrap();
    let reports = tokio::time::timeout(Duration::from_secs(60), tasks.finish())
        .await
        .expect("stopping does not wait for a held output");
    assert_eq!(reports.len(), 4);
    for (id, report) in &reports {
        assert!(report.is_some(), "{id} did not stop cleanly");
    }
    let (_, unknown) = reports.iter().find(|(id, _)| id == "unknown-base").unwrap();
    assert!(unknown.as_ref().unwrap().offline_acked);
    wal.close().await.unwrap();
}

/// A rules log holds an output whose package does not resolve (it may be one of its outputs)
/// with why, and checks it again; once it resolves without the rules capability it says so.
#[test]
fn a_rules_log_holds_an_output_whose_package_does_not_resolve() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='rules-held'\nstate_dir={:?}\n",
            root.join("state")
        ),
    )
    .unwrap();
    let runtime = fixture_runtime();
    let installed = install(root, "1.0.0");
    let missing = InstalledConnection {
        id: "missing".into(),
        version: "9.9.9".into(),
        ..installed.clone()
    };
    let mut channels = Channels::load(&path).unwrap();
    channels.installed = InstalledSources {
        connections: vec![missing.clone()],
        runtimes: vec![runtime],
        submitted: String::new(),
    };
    let pinned = Pinned::capture(
        &vec![missing],
        &channels,
        &[],
        &sample_log().edge,
        &path,
        &owners(),
    )
    .unwrap()
    .rules_only()
    .with_positions(root.join("delivery"))
    .with_credentials(Arc::new(Stored::default()))
    .unwrap();
    let (prepared, held) = pinned.assemble(None, None).unwrap();
    assert!(prepared.sinks.is_empty());
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].0, "missing");
    assert_eq!(held[0].1.reason, "Pinned adapter package is unavailable");
    let prepared = pinned.holding(prepared, held).unwrap();
    assert_eq!(prepared.sinks.len(), 1, "held, not dropped");
    // Installed now, but without the rules capability: not the rules log's. It leaves the
    // rules host with why, and is not held forever.
    let mut pinned = pinned;
    pinned.destinations[0].version = installed.version.clone();
    pinned.channels.installed.connections[0].version = installed.version;
    let Err(kyubi_sink_process::Error::NotHere(why)) =
        pinned.ready("missing", &prepared.shared, None)
    else {
        panic!("an output without the rules capability leaves the rules host");
    };
    assert_eq!(
        why,
        "missing does not take rule results, so the rules log does not deliver to it"
    );
}

/// A site's destination-host.toml that does not read, an output schemas file that does not
/// read, or more outputs than the worker budget hold only the outputs they concern; the shipped
/// memory budget stands in, and nothing stops the host.
#[test]
fn site_settings_that_do_not_read_hold_only_the_outputs_they_concern() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='settings-held'\nstate_dir={:?}\n",
            root.join("state")
        ),
    )
    .unwrap();
    let runtime = fixture_runtime();
    let installed = install(root, "1.0.0");
    let mut channels = Channels::load(&path).unwrap();
    let workers = crate::settings::effective(&path)
        .unwrap()
        .runtime
        .max_source_workers
        .get();
    let connections: Vec<_> = (0..=workers)
        .map(|n| InstalledConnection {
            id: format!("output-{n}"),
            ..installed.clone()
        })
        .collect();
    channels.installed = InstalledSources {
        connections: connections.clone(),
        runtimes: vec![runtime],
        submitted: String::new(),
    };
    let delivery = root.join("delivery");
    std::fs::create_dir_all(&delivery).unwrap();
    let pinned = |connections: &Vec<InstalledConnection>| {
        Pinned::capture(
            connections,
            &channels,
            &[],
            &sample_log().edge,
            &path,
            &owners(),
        )
        .unwrap()
        .with_positions(delivery.clone())
        .with_credentials(Arc::new(Stored::default()))
        .unwrap()
    };
    // One output more than the worker budget takes: only the last is held, with why.
    let (prepared, held) = pinned(&connections).assemble(None, None).unwrap();
    assert_eq!(prepared.sinks.len(), workers);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].0, format!("output-{workers}"));
    // In plain words on the screens; the settings name only in the program's log.
    assert!(
        !held[0].1.reason.contains("max_source_workers")
            && held[0].1.reason.contains("restart Kyubi"),
        "{:?}",
        held[0].1
    );
    assert!(held[0].1.details.contains("max_source_workers"));

    let first = vec![connections[0].clone()];
    // A site file that does not parse: the output is held, the host keeps the shipped budget.
    std::fs::write(
        delivery.join(kyubi_config::installed_sinks::DESTINATION_HOST_FILE),
        "start = [not toml",
    )
    .unwrap();
    let held_pinned = pinned(&first);
    let (prepared, held) = held_pinned.assemble(None, None).unwrap();
    assert!(prepared.sinks.is_empty());
    // In plain words; the file's name only in the program's log.
    assert_eq!(
        held[0].1.reason,
        "the site's output settings file cannot be read"
    );
    assert!(
        held[0]
            .1
            .details
            .contains("destination-host settings are invalid"),
        "{:?}",
        held[0].1
    );
    let shipped = kyubi_config::installed_sinks::destination_host(None, "")
        .unwrap()
        .delivery_memory_bytes;
    assert_eq!(prepared.shared.memory.bytes(), shipped.get());
    // The site's file fixed while the output is held: it recovers on the site's settings.
    std::fs::write(
        delivery.join(kyubi_config::installed_sinks::DESTINATION_HOST_FILE),
        kyubi_config::installed_sinks::DESTINATION_HOST
            .replace("wait_max_ms = 60000", "wait_max_ms = 1234"),
    )
    .unwrap();
    let recovered = held_pinned
        .ready(&held[0].0, &prepared.shared, None)
        .expect("the site's file reads now");
    assert_eq!(recovered.host_policy().wait_max_ms.get(), 1234);
    drop(recovered);
    std::fs::remove_file(delivery.join(kyubi_config::installed_sinks::DESTINATION_HOST_FILE))
        .unwrap();
    // An output schemas file that does not read: the outputs are held, nothing stops.
    std::fs::write(crate::output_schemas::file(&path), "[limits\n").unwrap();
    let (prepared, held) = pinned(&first).assemble(None, None).unwrap();
    assert!(prepared.sinks.is_empty());
    assert_eq!(held[0].1.reason, "the output schemas file cannot be read");
    assert!(
        held[0].1.details.contains("output schemas:"),
        "{:?}",
        held[0].1
    );
}

/// An output with the name of a source is held with why; an output repeating an earlier
/// output's name is held; the first keeps its name and starts (each checked alone).
#[test]
fn an_output_named_like_another_connection_is_held_alone() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='named-held'\nstate_dir={:?}\n",
            root.join("state")
        ),
    )
    .unwrap();
    let installed = install(root, "1.0.0");
    let first = InstalledConnection {
        id: "lake".into(),
        ..installed.clone()
    };
    let again = first.clone();
    let source = InstalledConnection {
        id: "plc".into(),
        resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
        ..installed.clone()
    };
    let named_like_source = InstalledConnection {
        id: "plc".into(),
        ..installed
    };
    let mut channels = Channels::load(&path).unwrap();
    let outputs = vec![first, again, named_like_source];
    channels.installed = InstalledSources {
        connections: [vec![source], outputs.clone()].concat(),
        runtimes: vec![fixture_runtime()],
        submitted: String::new(),
    };
    let (prepared, held) = Pinned::capture(
        &outputs,
        &channels,
        &[],
        &sample_log().edge,
        &path,
        &owners(),
    )
    .unwrap()
    .with_positions(root.join("delivery"))
    .with_credentials(Arc::new(Stored::default()))
    .unwrap()
    .assemble(None, None)
    .unwrap();
    assert_eq!(prepared.sinks.len(), 1, "the first lake starts");
    let reasons: Vec<_> = held
        .iter()
        .map(|(id, why)| (id.as_str(), why.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (
                "lake",
                "lake has the same name as another connection: rename one of them"
            ),
            (
                "plc",
                "plc has the same name as another connection: rename one of them"
            ),
        ]
    );
}

/// A held output that recovers labels by the label policy the site has now, never by the one
/// captured when the host started.
#[test]
fn a_recovered_output_labels_by_the_current_label_policy() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]
id='labels-now'
state_dir={:?}
",
            root.join("state")
        ),
    )
    .unwrap();
    let mut channels = Channels::load(&path).unwrap();
    channels.ontology = Some(crate::ontology::test_dictionary());
    let pinned = Pinned::capture(
        &vec![],
        &channels,
        &[],
        &sample_log().edge,
        &path,
        &owners(),
    )
    .unwrap();
    let policy = |p: &crate::site_language::LabelPolicy| serde_json::to_value(p).unwrap();
    let captured = policy(&pinned.words().unwrap().unwrap().labels);
    std::fs::write(
        path.with_file_name("screens.toml"),
        "[label_fallback]
order = [\"alias\"]
site_language = \"de\"
",
    )
    .unwrap();
    let now = policy(&pinned.words().unwrap().unwrap().labels);
    assert_ne!(now, captured);
    assert_eq!(
        now,
        serde_json::json!({"order": ["alias"], "site_language": "de"})
    );
}

/// A text setting of the upgrade fixture's set-up.
fn text_field(id: &str, default: &str) -> SetupField {
    SetupField {
        essential: None,
        draft: None,
        id: id.into(),
        label: id.into(),
        help: "Disposable fixture setting".into(),
        required: true,
        max_bytes: 256.try_into().unwrap(),
        kind: SetupValueKind::Text,
        default: Some(default.into()),
        apply: None,
    }
}

/// hole 60: a site saved under 1.0.0 (its format named `payload_shape`) upgrades through the
/// real collector store along the package's declared path (2.0.0 upgrades 1.0.0 and took the
/// contract's rename; 3.0.0 upgrades 2.0.0 and renames `endpoint` itself): one revision by
/// `upgrade`, its parent kept as it was, re-pinned to 3.0.0 with settings 3.0.0 admits, carried
/// once. A connection whose saved settings do not carry is left as saved, named with why, and
/// carries nothing else back; pinned to a version that cannot read it, its output is held with
/// that reason.
#[test]
fn an_upgrade_carries_a_saved_store_along_the_declared_path_as_one_revision() {
    use kyubi_adapter_contract::adapter_versions::{Carry, Compatibility, FORMAT, Served};
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let config = root.join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='upgrade-fixture'\nstate_dir={:?}\n",
            root.join("state")
        ),
    )
    .unwrap();
    let executable = PathBuf::from(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap());
    let runtime = RuntimeProfile {
        id: "fixture-python".into(),
        sha256: kyubi_config::installed_sources::fingerprint(
            &executable,
            crate::settings::bootstrap().packages.executable_bytes,
        )
        .unwrap(),
        executable: executable.to_str().unwrap().into(),
        arguments: vec!["{artifact}".into()],
    };
    let serves = vec![Served {
        level: "1".into(),
        shape: "shape@1".into(),
    }];
    let mut first = install_edited(root, "1.0.0", false, |m| {
        m.setup.fields.push(text_field("protocol_level", "1"));
        m.setup.fields.push(text_field("payload_shape", "shape@1"));
    });
    first.settings.values.extend([
        ("protocol_level".into(), "1".into()),
        ("payload_shape".into(), "shape@1".into()),
    ]);
    let mut broken = first.clone();
    broken.id = "broken".into();
    broken
        .settings
        .values
        .insert(FORMAT.into(), "shape@1".into());
    let mut collection = crate::workspace::capture(&config, &crate::state::store(&config)).unwrap();
    collection.version = 2;
    collection.replace_package_sources(InstalledSources {
        runtimes: vec![runtime],
        connections: vec![first.clone(), broken.clone()],
        ..Default::default()
    });
    let store = crate::state::store(&config);
    let planned =
        crate::workspace::connection_change(&config, &store, collection, None, "saved".into())
            .unwrap();
    let digest = planned.digest.clone();
    crate::workspace::commit_connection_change(&config, planned, &digest, Some("fixture")).unwrap();
    let parent = crate::mapping_bundle::current_name(&store)
        .unwrap()
        .unwrap();
    let saved = crate::mapping_bundle::read_collection(&store)
        .unwrap()
        .unwrap();
    // 2.0.0 took the contract's rename (`format`); 3.0.0 renames `endpoint` itself.
    install_edited(root, "2.0.0", false, |m| {
        m.compatibility = Compatibility {
            serves: serves.clone(),
            upgrades_from: vec!["1.0.0".into()],
            ..Default::default()
        };
        m.setup = m.compatibility.setup(m.setup.clone());
    });
    let third = install_edited(root, "3.0.0", false, |m| {
        m.compatibility = Compatibility {
            serves: serves.clone(),
            upgrades_from: vec!["2.0.0".into()],
            carries: vec![Carry {
                setting: "endpoint".into(),
                to: Some("address".into()),
                values: Default::default(),
                why: "the far side is an address".into(),
            }],
            ..Default::default()
        };
        m.setup.fields[0].id = "address".into();
        m.setup = m.compatibility.setup(m.setup.clone());
    });
    let carried = crate::workspace::carry_settings(&config).unwrap();
    let revision = carried.revision.unwrap();
    for said in [
        "`payload_shape` = `shape@1` is now `format` = `shape@1`",
        "1.0.0 is now 2.0.0",
        "2.0.0 is now 3.0.0",
        "`endpoint` = `fixture://destination` is now `address`",
    ] {
        assert!(revision.contains(said), "{said}: {revision}");
    }
    assert_eq!(carried.refused.len(), 1, "{:?}", carried.refused);
    assert_eq!(carried.refused[0].0, "broken");
    assert!(
        carried.refused[0].1.contains("which is saved too"),
        "{:?}",
        carried.refused
    );
    // One revision by `upgrade`; its parent holds the site as it was saved.
    let now = crate::mapping_bundle::current_name(&store)
        .unwrap()
        .unwrap();
    assert_eq!(
        now.parse::<u32>().unwrap(),
        parent.parse::<u32>().unwrap() + 1
    );
    assert_eq!(
        crate::mapping_bundle::read_collection_at(&store, &parent)
            .unwrap()
            .unwrap(),
        saved
    );
    let change = crate::mapping_history::last(&crate::mapping_history::dir_beside(&store))
        .unwrap()
        .unwrap();
    assert_eq!(change.by.as_str(), "upgrade");
    let loaded = crate::workspace::load(&config).unwrap().installed;
    let upgraded = &loaded.connections[0];
    assert_eq!(upgraded.version, "3.0.0");
    assert_eq!(upgraded.digest, third.digest);
    assert_eq!(
        upgraded.settings.values,
        BTreeMap::from([
            ("address".into(), "fixture://destination".into()),
            ("protocol_level".into(), "1".into()),
            (FORMAT.into(), "shape@1".into()),
        ])
    );
    assert_eq!(loaded.connections[1], broken, "left as saved");
    // Carried once: a second start finds nothing to carry.
    let again = crate::workspace::carry_settings(&config).unwrap();
    assert!(again.revision.is_none() && again.refused.len() == 1);
    // The upgraded output starts; one pinned to a version that cannot read what it saved is
    // held alone, with why.
    let policy = crate::settings::effective(&config).unwrap();
    let state = crate::state::dir(&config);
    crate::output_checks::output(&state, &loaded, upgraded, false, &policy).unwrap();
    let mut unread = broken.clone();
    unread.id = "unread".into();
    unread.version = "2.0.0".into();
    unread.digest = {
        use kyubi_adapter_contract::adapter::PackageRepository as _;
        kyubi_config::packages::DirectoryPackages::in_state(&state, policy.packages)
            .unwrap()
            .installed()
            .unwrap()
            .into_iter()
            .find(|p| p.manifest.version == "2.0.0")
            .unwrap()
            .digest
    };
    let Err(held) = crate::output_checks::output(&state, &loaded, &unread, false, &policy) else {
        panic!("settings that do not carry are held");
    };
    assert!(held.reason.contains("cannot take"), "{}", held.reason);
    assert!(
        held.details.contains("which is saved too"),
        "{}",
        held.details
    );
}
