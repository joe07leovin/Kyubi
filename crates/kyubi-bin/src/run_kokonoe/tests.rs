//! A package upgrade preserves the logical destination's confirmed prefix.
#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{
    LogStore as _, SeqId,
    adapter::{EntryPoint, PackageFile, PackageRepository as _},
    connection_setup::{SetupAdapter, SetupDraft, SetupField, SetupValueKind},
    installed_sources::{InstalledConnection, InstalledSources, RuntimeProfile, SourcePolicy},
    testing::{RecordingAlarms, sample_log, sample_records},
};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest, Sha256};

fn install(root: &Path, version: &str) -> InstalledConnection {
    let candidate = root.join(format!("candidate-{version}"));
    std::fs::create_dir(&candidate).unwrap();
    let script = include_str!("../../../../testdata/sink_fixture.py").replace(
        "        through=int.from_bytes",
        &format!(
            "        with open(os.path.join(os.environ[{:?}], 'delivered.txt'), 'a') as receipts:\n            receipts.write(''.join(str(int.from_bytes(bytes(e[:8]), 'big'))+'\\n' for e in op['envelopes']))\n        with open(os.path.join(os.environ[{0:?}], 'collector.txt'), 'w') as collector:\n            collector.write(os.environ[{1:?}])\n        through=int.from_bytes",
            kyubi_core::adapter_source::DATA_DIRECTORY_ENV,
            kyubi_core::adapter_source::COLLECTOR_ID_ENV,
        ),
    ).replace(
        "elif name=='maintain': result={'result':'maintained'}",
        &format!("elif name=='maintain':\n        waiting=os.path.join(os.environ[{:?}], 'maintaining')\n        open(waiting,'w').close()\n        while os.path.exists(waiting): time.sleep(0.001)\n        result={{'result':'maintained'}}", kyubi_core::adapter_source::DATA_DIRECTORY_ENV),
    );
    std::fs::write(candidate.join("fixture.py"), &script).unwrap();
    let mut delivery: DeliveryPolicy =
        toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    delivery.batch_records = 2.try_into().unwrap();
    let mut manifest = kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact { file: PackageFile {
            path: "fixture.py".into(),
            sha256: kyubi_core::Hash32::from_bytes(Sha256::digest(script.as_bytes()).into())
                .to_string(),
            bytes: script.len() as u64,
        }, version: version.into() },
        SetupAdapter {
            device_identity: Vec::new(),
            id: "upgrade-fixture".into(),
            label: "Upgrade fixture".into(),
            description: "Disposable delivery qualification".into(),
            fields: vec![SetupField {
                id: "endpoint".into(),
                label: "Endpoint".into(),
                help: "Disposable fixture endpoint".into(),
                required: true,
                max_bytes: 256.try_into().unwrap(),
                kind: SetupValueKind::Text,
                default: Some("fixture://destination".into()),
            }],
            actions: vec![],
        },
        delivery,
        serde_json::from_str(include_str!("../../../../testdata/source-rating.json")).unwrap(),
        vec![],
        vec!["fixture-delivery".into()],
        Default::default(),
    )
    .unwrap();
    manifest.version = version.into();
    manifest.platforms = vec!["portable".into()];
    manifest.entry = EntryPoint::Runtime {
        runtime: "fixture-python".into(),
        artifact: "fixture.py".into(),
        arguments: vec![],
    };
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
            values: BTreeMap::from([("endpoint".into(), "fixture://destination".into())]),
        },
        channels: vec![],
        policy: toml::from_str::<SourcePolicy>(kyubi_config::installed_sources::DEFAULTS).unwrap(),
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
    let metrics = Arc::new(crate::ops_metrics::Metrics::default());
    let prepared = Pinned::capture(
        &vec![destination],
        &channels,
        &[],
        &sample_log().edge,
        &path,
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
    let capture = || Pinned::capture(&vec![], &channels, &[], &sample_log().edge, &path);
    // No stored mapping at all still starts, with none.
    assert!(capture().unwrap().mappings.is_empty());
    let store = crate::state::store(&path);
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(&store, "not a mapping\n\u{0}\u{1}").unwrap();
    let err = capture().err().expect("an unreadable mapping must stop start-up");
    assert!(format!("{err:#}").contains("cannot be read"), "{err:#}");
}
