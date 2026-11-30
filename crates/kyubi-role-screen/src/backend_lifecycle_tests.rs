//! Same durable input stream with HTTP absent, serving, and restarted.
use super::*;
use crate::backend::Backend;
use kyubi_base::role::{Role as _, Service as _};
use tokio_util::sync::CancellationToken;

fn small_cadence(config: &Path) {
    let mut screens: toml::Table =
        toml::from_str(include_str!("../../../config/screens.toml")).unwrap();
    screens["refresh_ms"] = toml::Value::Integer(10);
    screens["rule_wait_check_ms"] = toml::Value::Integer(10);
    std::fs::write(
        config.with_file_name("screens.toml"),
        toml::to_string(&screens).unwrap(),
    )
    .unwrap();
}

fn http_settings(config: &Path, enabled: bool) {
    let mut settings = kyubi_front_door::settings::Settings::bundled().unwrap();
    settings.enabled = enabled;
    settings.bind = "127.0.0.1:0".parse().unwrap();
    for identity in &mut settings.identities {
        identity.reference = "test:front-door".into();
    }
    std::fs::write(
        config.with_file_name("front-door.toml"),
        toml::to_string(&settings).unwrap(),
    )
    .unwrap();
}

fn sealed_documents(config: &Path) -> Vec<Vec<u8>> {
    let dir = kyubi_collector::state::dir(config).join("documents-log");
    let owners = Arc::new(kyubi_documents::owners());
    let reader = kyubi_collector::log_view::open(&dir, &owners).unwrap();
    let mut after = None;
    let mut records = Vec::new();
    loop {
        let rows = reader
            .rows_since_blocking(after, kyubi_core::Limit::new(100).unwrap())
            .unwrap();
        let Some(last) = rows.last() else { break };
        after = Some(last.id());
        for row in rows {
            row.record()
                .open::<kyubi_documents::DocumentRecord>()
                .unwrap()
                .unwrap();
            records.push(row.record().to_bytes());
        }
    }
    records
}

#[test]
fn normal_role_registers_a_backend_even_when_http_is_disabled() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    http_settings(&config, false);
    let context = context(&config);
    let services = crate::Screen.services();
    let prepared = services
        .iter()
        .filter(|service| service.prepare(&context).unwrap().is_some())
        .count();
    assert_eq!(
        prepared, 1,
        "disabled HTTP must leave one independent backend service"
    );
}

#[test]
fn http_never_creates_a_backend_and_duplicate_or_cross_site_ownership_refuses() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    small_cadence(&config);
    http_settings(&config, true);
    let context = context(&config);
    let backend = Backend::new(pinned);
    let door = crate::Door {
        backend: backend.clone(),
    };
    run(async {
        let stop_http = CancellationToken::new();
        let before = door
            .prepare(&context)
            .unwrap()
            .unwrap()
            .start(stop_http)
            .await;
        assert!(before.is_err(), "HTTP created an unowned backend");
        let stop = CancellationToken::new();
        let running = backend
            .prepare(&context)
            .unwrap()
            .unwrap()
            .start(stop.clone())
            .await
            .unwrap();
        let ports = backend.ports(&config).unwrap();
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut settings: kyubi_front_door::settings::Settings = toml::from_str(
            &std::fs::read_to_string(config.with_file_name("front-door.toml")).unwrap(),
        )
        .unwrap();
        settings.bind = occupied.local_addr().unwrap();
        std::fs::write(
            config.with_file_name("front-door.toml"),
            toml::to_string(&settings).unwrap(),
        )
        .unwrap();
        assert!(
            door.prepare(&context)
                .unwrap()
                .unwrap()
                .start(CancellationToken::new())
                .await
                .is_err(),
            "HTTP stole an occupied address"
        );
        let other = config.with_file_name("another-site.toml");
        assert!(backend.ports(&other).is_err());
        assert!(
            backend
                .prepare(&context)
                .unwrap()
                .unwrap()
                .start(CancellationToken::new())
                .await
                .is_err()
        );
        assert!(Arc::ptr_eq(&ports, &backend.ports(&config).unwrap()));
        let closed = ports.documents.closed().unwrap();
        stop.cancel();
        running.await.unwrap();
        assert!(backend.ports(&config).is_err());
        drop(ports);
        assert_eq!(
            closed.recv_timeout(Duration::from_secs(5)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
            "backend writer did not close"
        );
    });
}

/// The service's stop closes both writers' logs before it returns, while a borrower (a worker
/// that upgraded the ports a moment ago) still holds them: never on the last borrower's drop.
#[test]
fn a_stopped_backend_closes_its_logs_while_a_borrower_still_holds_the_ports() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    small_cadence(&config);
    let context = context(&config);
    let backend = Backend::new(pinned);
    run(async {
        let stop = CancellationToken::new();
        let running = backend
            .prepare(&context)
            .unwrap()
            .unwrap()
            .start(stop.clone())
            .await
            .unwrap();
        let borrower = backend.ports(&config).unwrap();
        let documents_closed = borrower.documents.closed().unwrap();
        let access_closed = borrower.access.closed().unwrap();
        stop.cancel();
        running.await.unwrap();
        for closed in [documents_closed, access_closed] {
            assert_eq!(
                closed.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected),
                "a writer outlived the service's stop"
            );
        }
        drop(borrower);
    });
}

#[test]
fn a_stopped_backend_remains_owned_until_its_last_borrower_releases_the_ports() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    small_cadence(&config);
    let context = context(&config);
    let backend = Backend::new(pinned);
    run(async {
        let start = |stop| backend.prepare(&context).unwrap().unwrap().start(stop);
        let stop = CancellationToken::new();
        let running = start(stop.clone()).await.unwrap();
        let ports = backend.ports(&config).unwrap();
        let another = ports.clone();
        let documents_closed = ports.documents.closed().unwrap();
        let access_closed = ports.access.closed().unwrap();
        stop.cancel();
        running.await.unwrap();
        assert!(
            backend.ports(&config).is_err(),
            "stopped service accepted a borrower"
        );
        // Both the first and the last remaining borrower prevent replacement admission.
        for borrower in [ports, another] {
            match start(CancellationToken::new()).await {
                Err(error) => assert_eq!(error.to_string(), "site backend is already running"),
                Ok(_) => panic!("replacement started while retired ports were still borrowed"),
            }
            assert!(backend.ports(&config).is_err());
            drop(borrower);
        }
        for closed in [documents_closed, access_closed] {
            assert_eq!(
                closed.recv_timeout(Duration::from_secs(5)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
                "retired writer did not close"
            );
        }
        let stop = CancellationToken::new();
        let replacement = start(stop.clone()).await.unwrap();
        let ports = backend.ports(&config).unwrap();
        let documents_closed = ports.documents.closed().unwrap();
        let access_closed = ports.access.closed().unwrap();
        stop.cancel();
        replacement.await.unwrap();
        assert!(backend.ports(&config).is_err());
        drop(ports);
        for closed in [documents_closed, access_closed] {
            assert_eq!(
                closed.recv_timeout(Duration::from_secs(5)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
                "replacement writer did not close"
            );
        }
    });
}

fn walk(mode: &str) -> (Vec<Vec<u8>>, serde_json::Value) {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    small_cadence(&config);
    crate::ask_setup::data_keys(&config);
    let learning = dir.path().join("learning");
    std::fs::create_dir_all(&learning).unwrap();
    std::fs::write(
        learning.join("range.toml"),
        "id='range'\nlabel='Range'\ndescription='Speed'\nkind='normal-range'\ninputs=['speed']\n",
    )
    .unwrap();
    let folder = dir.path().join("documents/logbooks");
    std::fs::create_dir_all(&folder).unwrap();
    http_settings(&config, mode != "off");
    let context = context(&config);
    let backend = Backend::new(pinned);
    let door = crate::Door {
        backend: backend.clone(),
    };
    // Mapping fixture admission is synchronous and owns its own runtime.
    run(async {
        let stop_backend = CancellationToken::new();
        let running = backend
            .prepare(&context)
            .unwrap()
            .unwrap()
            .start(stop_backend.clone())
            .await
            .unwrap();
        let ports = backend.ports(&config).unwrap();
        let _ = ports.prepared().unwrap();
        ports.reads.bind(HashMap::from([(
            ("press-1".into(), "D:1".into()),
            "speed".into(),
        )]));
        let mut http = if mode == "off" {
            assert!(door.prepare(&context).unwrap().is_none());
            None
        } else {
            let stop = CancellationToken::new();
            let serve = door
                .prepare(&context)
                .unwrap()
                .unwrap()
                .start(stop.clone())
                .await
                .unwrap();
            Some((stop, tokio::spawn(serve)))
        };
        for phase in 0..3_u16 {
            // In restart mode the middle phase runs while HTTP is stopped altogether.
            if mode == "restart" && phase == 1 {
                let (stop, task) = http.take().unwrap();
                stop.cancel();
                tokio::time::timeout(Duration::from_secs(5), task)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
            }
            if mode == "restart" && phase == 2 {
                let stop = CancellationToken::new();
                let serve = door
                    .prepare(&context)
                    .unwrap()
                    .unwrap()
                    .start(stop.clone())
                    .await
                    .unwrap();
                http = Some((stop, tokio::spawn(serve)));
            }
            // Written beside the folder and moved in whole: the engine watching it never sees
            // the file half written (an empty first version would differ between walks).
            let written = dir.path().join(format!("shift-{phase}.txt"));
            std::fs::write(
                &written,
                format!("2026-11-22 06:00 EXAMPLE pump A shift {phase}: checked and running\n"),
            )
            .unwrap();
            std::fs::rename(&written, folder.join(format!("shift-{phase}.txt"))).unwrap();
            seal(
                &config,
                (0..8_u16)
                    .map(|n| reading(1, phase * 8 + n, None))
                    .collect(),
            )
            .await;
            until(
                "documents and learning progress without an HTTP request",
                || {
                    documents(&ports, None).documents.len() == usize::from(phase + 1)
                        && ports.learning_view().unwrap().packs.iter().any(|pack| {
                            pack.id == "range"
                                && pack
                                    .ranges
                                    .iter()
                                    .any(|range| range.count == u64::from(phase + 1) * 8)
                        })
                },
            )
            .await;
            assert!(
                Arc::ptr_eq(&ports, &backend.ports(&config).unwrap()),
                "HTTP replaced backend ownership"
            );
        }
        let before_hostile = documents(&ports, None).documents.len();
        let refused = api::Uploads::upload(
            &*ports,
            &person("engineer"),
            api::DocumentUpload {
                name: "../../escape.txt".into(),
                kind: None,
                from: None,
                content: "malformed-base64!".into(),
            },
        )
        .await;
        assert!(refused.is_err());
        assert_eq!(documents(&ports, None).documents.len(), before_hostile);
        let learned = serde_json::to_value(ports.learning_view().unwrap()).unwrap();
        if let Some((stop, task)) = http.take() {
            stop.cancel();
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
        }
        // Durable independent readback after the sole backend writer has closed.
        let closed = ports.documents.closed().unwrap();
        stop_backend.cancel();
        running.await.unwrap();
        drop(ports);
        assert_eq!(
            closed.recv_timeout(Duration::from_secs(5)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
            "backend writer did not close"
        );
        let evidence = sealed_documents(&config);
        assert!(!evidence.is_empty());
        (evidence, learned)
    })
}

#[test]
fn identical_durable_stream_and_learning_with_http_off_on_and_restarted() {
    let off = walk("off");
    let on = walk("on");
    let restarted = walk("restart");
    assert_eq!(off, on, "HTTP changed sealed document evidence or learning");
    assert_eq!(
        off, restarted,
        "HTTP restart changed or duplicated durable evidence"
    );
}
