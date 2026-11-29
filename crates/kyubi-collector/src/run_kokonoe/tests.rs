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

/// The fixture package; with `token`, it declares one credential field its connection must
/// resolve.
fn install_with(root: &Path, version: &str, token: bool) -> InstalledConnection {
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
            values: BTreeMap::from([("endpoint".into(), "fixture://destination".into())])
                .into_iter()
                .chain(token.then(|| {
                    // A reference nothing resolves: the credential is missing.
                    (
                        "token".into(),
                        "env:KYUBI_HELD_OUTPUT_FIXTURE_TOKEN_NEVER_SET".into(),
                    )
                }))
                .collect(),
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

/// One output that cannot be prepared is held with its own reason; the healthy one delivers,
/// reading is never stopped, and a held output starts on its own once its cause is gone, with
/// no restart (hole 41).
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
    let current = library.get("sql-context").unwrap().cite();
    let older = format!(
        "sql-context@{}",
        library.get("sql-context").unwrap().version + 1
    );
    for (output, base) in [
        ("unknown-base", "nosuch@1".to_owned()),
        ("other-version", older.clone()),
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
    let prepared = Pinned::capture(
        &connections,
        &channels,
        &[],
        &sample_log().edge,
        &path,
        &owners(),
    )
    .unwrap()
    .with_positions(delivery.clone())
    .with_credentials(Arc::new(
        kyubi_security::credentials::Resolver::environment(),
    ))
    .unwrap()
    .observed(metrics.clone())
    .build()
    .expect("one output that cannot be prepared never stops the others");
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
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let delivered = face("destination")
                .is_some_and(|sample| sample.acknowledged == Some(SeqId::new(4).unwrap()));
            if delivered
                && held("unknown-base").is_some()
                && held("other-version").is_some()
                && held("no-token").is_some()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the healthy output delivers and every other output shows why it is held");
    let unknown = held("unknown-base").unwrap();
    assert!(
        unknown.contains("signed on nosuch@1") && unknown.contains("re-sign"),
        "{unknown}"
    );
    let other = held("other-version").unwrap();
    assert!(
        other.contains(&format!("signed on {older}")) && other.contains(&current),
        "{other}"
    );
    let no_token = held("no-token").unwrap();
    assert!(!no_token.is_empty(), "{no_token}");

    // Fixed without a restart: the contract the output was held for is gone, and on its next
    // check it starts and delivers what it has not.
    std::fs::remove_file(contracts.join("other-version.json")).unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if face("other-version")
                .is_some_and(|sample| sample.acknowledged == Some(SeqId::new(4).unwrap()))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("a held output starts on its own once its cause is gone");
    drop(tasks);
    wal.close().await.unwrap();
}
