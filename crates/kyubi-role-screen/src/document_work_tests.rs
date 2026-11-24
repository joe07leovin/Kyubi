//! The real owner remains usable during CPU preparation; bounded admission survives cancellation.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::LogReplay as _;
use std::future::Future as _;
use std::task::Poll;

fn file(name: &str) -> api::DocumentUpload {
    api::DocumentUpload {
        name: name.into(),
        kind: Some("logbook".into()),
        from: None,
        content: String::new(),
    }
}
fn start(config: &Path, prepare: Preparation) -> Arc<DocumentSide> {
    DocumentSide::start_prepared(
        config,
        kyubi_core::EdgeId::new("edge-test").unwrap(),
        Duration::from_millis(1),
        kyubi_core::Limit::new(1000).unwrap(),
        || kyubi_core::TimestampMs::new(1_763_400_000_000),
        prepare,
    )
    .unwrap()
}
#[test]
fn slow_preparation_keeps_decisions_responsive_and_drains_admitted_uploads_after_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let config = crate::front_door::tests::config_in(dir.path());
    crate::front_door::tests::document_keys(&config);
    let mut settings: toml::Table =
        toml::from_str(include_str!("../../../config/documents.toml")).unwrap();
    settings.insert("work_items".into(), toml::Value::Integer(1));
    std::fs::write(
        config.with_file_name("documents.toml"),
        toml::to_string(&settings).unwrap(),
    )
    .unwrap();
    let (entered, entry) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let released = std::sync::Mutex::new(released);
    let side = start(
        &config,
        Arc::new(move |shared, settings, upload| {
            if upload.name == "slow.txt" {
                entered.send(()).unwrap();
                released.lock().unwrap().recv().unwrap();
            }
            prepare::prepare(shared, settings, upload)
        }),
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let first = rt
        .block_on(side.upload(file("first.txt"), b"P-101 first maintenance".to_vec(), 1))
        .unwrap();
    let mut slow = Box::pin(side.upload(file("slow.txt"), b"P-102 slow maintenance".to_vec(), 2));
    rt.block_on(std::future::poll_fn(|cx| {
        assert!(slow.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    }));
    entry.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut pending =
        Box::pin(side.upload(file("queued.txt"), b"P-103 queued maintenance".to_vec(), 3));
    rt.block_on(std::future::poll_fn(|cx| {
        assert!(pending.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    }));
    assert_eq!(
        rt.block_on(side.upload(file("refused.txt"), b"P-104 refused".to_vec(), 4))
            .unwrap_err(),
        api::Error::TryLater
    );
    let view = side.view(&first.version, &[]).unwrap().unwrap();
    side.decide(&first.version, true, "owner", view, 5, &[])
        .unwrap();
    assert!(
        side.shared
            .read()
            .unwrap()
            .documents
            .get(&first.version)
            .unwrap()
            .decision
            .is_some()
    );
    drop(slow);
    drop(pending); // Admitted work belongs to the engine after HTTP cancellation.
    release.send(()).unwrap();
    side.finish();
    assert_eq!(side.shared.read().unwrap().documents.versions().len(), 3);
    assert_eq!(
        rt.block_on(side.upload(file("after.txt"), b"P-105 after stop".to_vec(), 6))
            .unwrap_err(),
        api::Error::Unavailable
    );
    drop(side);
    let again = start(&config, Arc::new(prepare::prepare));
    assert_eq!(again.shared.read().unwrap().documents.versions().len(), 3);
    again.finish();
}

#[test]
fn tiny_scan_turns_continue_past_invalid_entries_and_never_accept_a_growing_file_over_budget() {
    let dir = tempfile::tempdir().unwrap();
    let config = crate::front_door::tests::config_in(dir.path());
    let folder = dir.path().join("documents");
    let logs = folder.join("logbooks");
    std::fs::create_dir_all(&logs).unwrap();
    for n in 0..50 {
        std::fs::write(logs.join(format!(".{n}")), b"ignored").unwrap();
    }
    for n in 0..20 {
        std::fs::write(
            logs.join(format!("{n}.txt")),
            format!("P-{n:03} maintenance"),
        )
        .unwrap();
    }
    let mut settings = Settings::shipped().unwrap();
    settings.scan_entries = 3.try_into().unwrap();
    settings.scan_bytes = 64.try_into().unwrap();
    settings.document_bytes = 64;
    let store = Store::open(&dir.path().join("store")).unwrap();
    let mut scanner = scan::Scanner::new(&config, &folder, &dir.path().join("state"), &settings);
    let mut seen = std::collections::BTreeSet::new();
    for turn in 0..100 {
        let mut bytes = 0;
        while let Some(candidate) = scanner.next(&settings, &store, &config, turn) {
            let (upload, _) = candidate.unwrap();
            bytes += upload.content.len();
            seen.insert(upload.name);
        }
        assert!(bytes <= settings.scan_bytes.get());
        scanner.turn(&settings);
        if seen.len() == 20 {
            break;
        }
    }
    assert_eq!(seen.len(), 20);
    std::fs::write(logs.join("0.txt"), [b'x'; 65]).unwrap();
    let mut refused = false;
    for turn in 0..100 {
        while let Some(candidate) = scanner.next(&settings, &store, &config, turn) {
            if let Err((name, why)) = candidate
                && name == "0.txt"
            {
                assert!(why.contains("document_bytes"));
                refused = true;
            }
        }
        scanner.turn(&settings);
        if refused {
            break;
        }
    }
    assert!(refused);
    assert_eq!(std::fs::read(logs.join("0.txt")).unwrap(), [b'x'; 65]);
}

#[test]
fn many_legal_watched_versions_continue_and_reopen_without_rewriting_originals() {
    let dir = tempfile::tempdir().unwrap();
    let config = crate::front_door::tests::config_in(dir.path());
    crate::front_door::tests::document_keys(&config);
    let mut settings: toml::Table =
        toml::from_str(include_str!("../../../config/documents.toml")).unwrap();
    for (key, value) in [
        ("scan_entries", 2),
        ("scan_bytes", 64),
        ("document_bytes", 64),
        ("work_items", 1),
        ("documents", 2),
        ("store_versions", 13),
    ] {
        settings.insert(key.into(), toml::Value::Integer(value));
    }
    std::fs::write(
        config.with_file_name("documents.toml"),
        toml::to_string(&settings).unwrap(),
    )
    .unwrap();
    let logs = dir.path().join("documents/logbooks");
    std::fs::create_dir_all(&logs).unwrap();
    for n in 0..12 {
        std::fs::write(
            logs.join(format!("{n}.txt")),
            format!("P-{n:03} maintenance"),
        )
        .unwrap();
    }
    let side = start(&config, Arc::new(prepare::prepare));
    let wait = |count| {
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while side.shared.read().unwrap().receipts.versions.len() < count {
            assert!(
                std::time::Instant::now() < until,
                "watched continuation did not publish {count} versions"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait(12);
    std::fs::write(logs.join("0.txt"), b"P-000 changed maintenance").unwrap();
    wait(13);
    side.finish();
    assert_eq!(
        std::fs::read(logs.join("0.txt")).unwrap(),
        b"P-000 changed maintenance"
    );
    let evicted = (1..12)
        .map(|n| format!("P-{n:03} maintenance").into_bytes())
        .find(|bytes| {
            !side
                .shared
                .read()
                .unwrap()
                .documents
                .has(&kyubi_documents::version(bytes))
        })
        .unwrap();
    drop(side);
    let before = sealed_head(&config);
    let again = start(&config, Arc::new(prepare::prepare));
    assert_eq!(again.shared.read().unwrap().receipts.versions.len(), 13);
    assert_eq!(again.shared.read().unwrap().documents.versions().len(), 2);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for _ in 0..3 {
        assert!(
            rt.block_on(again.upload(file("old-copy.txt"), evicted.clone(), 99))
                .unwrap()
                .known
        );
    }
    assert_eq!(
        rt.block_on(again.upload(file("over-quota.txt"), b"P-999 not accepted".to_vec(), 100))
            .unwrap_err(),
        api::Error::Budget
    );
    again.finish();
    assert_eq!(
        sealed_head(&config),
        before,
        "display eviction must never manufacture another receipt"
    );
}

fn sealed_head(config: &Path) -> kyubi_core::ChainHead {
    let settings = Settings::for_config(config).unwrap();
    let store = Store::open(&store_dir(config)).unwrap();
    let rebuild = Rebuild {
        config: config.to_owned(),
        log: LogId::derived(kyubi_core::EdgeId::new("edge-test").unwrap()),
        log_dir: kyubi_collector::state::dir(config).join("documents-log"),
        policy: kyubi_collector::settings::effective(config)
            .unwrap()
            .storage,
        owners: Arc::new(kyubi_documents::owners()),
        page: kyubi_core::Limit::new(1000).unwrap(),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (wal, _, _, _) = rebuild.run(config, &settings, &store).await.unwrap();
        let wal = wal.unwrap();
        let head = wal.head().unwrap();
        wal.close().await.unwrap();
        head
    })
}

#[test]
fn small_encrypted_attachment_fits_a_turn_smaller_than_its_per_file_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let config = crate::front_door::tests::config_in(dir.path());
    crate::front_door::tests::document_keys(&config);
    let mut settings = Settings::shipped().unwrap();
    settings.scan_bytes = 4096.try_into().unwrap();
    settings.scan_entries = 2.try_into().unwrap();
    let ask = crate::ask_setup::Settings::load(&config).unwrap();
    let upload = api::Upload {
        name: "small.txt".into(),
        media_type: "text/plain".into(),
        text: "P-101 maintenance".into(),
    };
    crate::ask_setup::keep_upload(
        &config,
        &ask.uploads,
        &upload,
        "owner",
        1,
        settings.storage_budget(),
    )
    .unwrap();
    let store = Store::open(&store_dir(&config)).unwrap();
    let mut scanner = scan::Scanner::new(
        &config,
        &dir.path().join("documents"),
        &kyubi_collector::state::dir(&config),
        &settings,
    );
    let mut found = false;
    for turn in 0..20 {
        while let Some(candidate) = scanner.next(&settings, &store, &config, turn) {
            let (file, legacy) = candidate.unwrap();
            assert_eq!(file.name, upload.name);
            assert_eq!(file.content, upload.text.as_bytes());
            assert!(legacy.is_none());
            found = true;
        }
        scanner.turn(&settings);
        if found {
            break;
        }
    }
    assert!(found);
}

#[test]
fn legacy_attachment_name_fits_a_small_turn_when_modern_metadata_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let config = crate::front_door::tests::config_in(dir.path());
    let mut settings = Settings::shipped().unwrap();
    settings.scan_bytes = 512.try_into().unwrap();
    settings.scan_entries = 2.try_into().unwrap();
    let state = kyubi_collector::state::dir(&config);
    let uploads = state.join("uploads");
    std::fs::create_dir_all(&uploads).unwrap();
    let content = b"P-101 maintenance";
    let digest = kyubi_documents::version(content);
    std::fs::write(uploads.join(&digest), content).unwrap();
    let metadata = serde_json::json!({"digest": digest, "name": "legacy.txt"});
    std::fs::write(uploads.join("index.jsonl"), format!("{metadata}\n")).unwrap();
    let store = Store::open(&store_dir(&config)).unwrap();
    let mut scanner = scan::Scanner::new(&config, &dir.path().join("documents"), &state, &settings);
    let mut found = false;
    for turn in 0..20 {
        while let Some(candidate) = scanner.next(&settings, &store, &config, turn) {
            let (file, legacy) = candidate.unwrap();
            assert_eq!(file.name, "legacy.txt");
            assert_eq!(file.content, content);
            assert_eq!(legacy, Some(uploads.join(&digest)));
            found = true;
        }
        scanner.turn(&settings);
        if found {
            break;
        }
    }
    assert!(found);
    assert_eq!(std::fs::read(uploads.join(digest)).unwrap(), content);
}
