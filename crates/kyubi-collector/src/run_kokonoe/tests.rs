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
    let candidate = root.join(format!("candidate-{version}"));
    std::fs::create_dir(&candidate).unwrap();
    let script = include_str!("../../../../testdata/sink_fixture.py").replace(
        "        through=int.from_bytes",
        &format!(
            "        with open(os.path.join(os.environ[{:?}], 'delivered.txt'), 'a') as receipts:\n            receipts.write(''.join(str(int.from_bytes(bytes(e[:8]), 'big'))+'\\n' for e in op['envelopes']))\n        with open(os.path.join(os.environ[{0:?}], 'collector.txt'), 'w') as collector:\n            collector.write(os.environ[{1:?}])\n        through=int.from_bytes",
            kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV,
            kyubi_adapter_contract::adapter_source::COLLECTOR_ID_ENV,
        ),
    ).replace(
        "elif name=='maintain': result={'result':'maintained'}",
        &format!("elif name=='maintain':\n        waiting=os.path.join(os.environ[{:?}], 'maintaining')\n        open(waiting,'w').close()\n        while os.path.exists(waiting): time.sleep(0.001)\n        result={{'result':'maintained'}}", kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV),
    );
    std::fs::write(candidate.join("fixture.py"), &script).unwrap();
    let mut delivery: DeliveryPolicy =
        toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    delivery.batch_records = 2.try_into().unwrap();
    delivery.idle_ms = 1.try_into().unwrap();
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
            fields: vec![
                SetupField {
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
                },
                // An optional login reference: resolved only when an output sets it.
                SetupField {
                    essential: None,
                    draft: None,
                    id: "token".into(),
                    label: "Token reference".into(),
                    help: "Optional reference".into(),
                    required: false,
                    max_bytes: 128.try_into().unwrap(),
                    kind: SetupValueKind::Reference,
                    default: None,
                    apply: None,
                },
            ],
            actions: vec![],
        },
        delivery,
        serde_json::from_str(include_str!("../../../../testdata/source-rating.json")).unwrap(),
        vec![kyubi_credentials::CredentialDeclaration {
            field: "token".into(),
            purpose: kyubi_credentials::CredentialPurpose::Token,
            value_max_bytes: 64.try_into().unwrap(),
        }],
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
            values: BTreeMap::from([
                ("endpoint".into(), "fixture://destination".into()),
                ("token".into(), String::new()),
            ]),
        },
        channels: vec![],
        policy: toml::from_str::<SourcePolicy>(kyubi_config::installed_sources::DEFAULTS).unwrap(),
    }
}

fn prepare(
    root: &Path,
    destinations: Vec<InstalledConnection>,
    runtime: &RuntimeProfile,
) -> (Prepared, PathBuf, Arc<crate::ops_metrics::Metrics>) {
    let path = root.join("channels.toml");
    let mut channels = Channels::load(&path).unwrap();
    channels.installed = InstalledSources {
        connections: destinations.clone(),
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
    let delivering = launches
        .iter()
        .find(|l| l.connection.id == "destination")
        .unwrap();
    let outer = kyubi_process::fingerprint_directory(
        &root.join("delivery/packages"),
        &namespace(delivering).unwrap(),
    )
    .unwrap();
    let receipt = kyubi_process::fingerprint_directory(&outer, &sample_log().genesis().to_string())
        .unwrap()
        .join("delivered.txt");
    let metrics = Arc::new(crate::ops_metrics::Metrics::new(
        crate::engine_ports::system_clock(),
    ));
    let prepared = Pinned::capture(
        &destinations,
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
    let (prepared, old_receipt, metrics) = prepare(root, vec![first.clone()], &runtime);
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
    let (prepared, new_receipt, metrics) = prepare(root, vec![upgraded], &runtime);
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

/// One output that cannot start (an unreadable contract, a missing credential, settings the
/// package refuses) is held with why; the healthy output beside them delivers (hole 41).
#[tokio::test]
async fn one_output_that_cannot_start_is_held_with_why_and_the_others_deliver() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = root.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='held-fixture'\nstate_dir={:?}\n",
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
    wal.append(sample_records(1..4)).await.unwrap();
    let healthy = install(root, "1.0.0");
    let named = |id: &str| InstalledConnection {
        id: id.into(),
        ..healthy.clone()
    };
    let mut credential = named("credential");
    credential
        .settings
        .values
        .insert("token".into(), "env:KYUBI_TEST_NO_SUCH_SECRET_HELD".into());
    let mut profile = named("profile");
    profile
        .settings
        .values
        .insert("endpoint".into(), "x".repeat(300));
    // A contract signed on a version this build no longer reads.
    let contracts = root.join("delivery").join(crate::output_contracts::FOLDER);
    std::fs::create_dir_all(&contracts).unwrap();
    std::fs::write(
        contracts.join("contract.json"),
        r#"{"output":"contract","version":1,"base":"no-such-schema@1","line":[]}"#,
    )
    .unwrap();
    let (prepared, receipt, metrics) = prepare(
        root,
        vec![healthy.clone(), named("contract"), credential, profile],
        &runtime,
    );
    let held: BTreeMap<String, String> = prepared.held().iter().cloned().collect();
    assert_eq!(
        held.keys().map(String::as_str).collect::<Vec<_>>(),
        ["contract", "credential", "profile"],
        "{held:#?}"
    );
    assert!(
        held["contract"].contains("contract of contract cannot be checked"),
        "{held:?}"
    );
    assert!(held["credential"].contains("credential"), "{held:?}");
    assert!(!held["profile"].is_empty());
    let probe = metrics.face("probe");
    probe.link(kyubi_adapter_contract::operations::LinkState::Closed);
    eprintln!("PROBE faces {:?}", metrics.faces().iter().map(|(f, _)| f.clone()).collect::<Vec<_>>());
    // Each held output says why where the Outputs screen reads it.
    for id in held.keys() {
        assert!(
            metrics
                .faces()
                .iter()
                .any(|(face, sample)| face == id && sample.diagnostic.is_some()),
            "{id} shows no reason: {:?}",
            metrics
                .faces()
                .iter()
                .map(|(f, s)| (f.clone(), s.diagnostic.clone(), s.state))
                .collect::<Vec<_>>()
        );
    }
    // The healthy output delivers everything, alone.
    deliver(
        prepared,
        &wal.reader(),
        &metrics,
        SeqId::new(3).unwrap(),
        &receipt,
    )
    .await;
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
    let (prepared, receipt, metrics) = prepare(root.path(), vec![destination], &runtime);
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
