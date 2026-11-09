//! Real child-process conformance. Python is a disposable fixture, not a PLC4X qualification.
#![allow(clippy::unwrap_used)]
use kyubi_core::{
    DeviceId,
    adapter::InstalledAdapter,
    adapter_source::{WireChannel, WireProtocol},
    connection_setup::SetupDraft,
};
use kyubi_process::{Admission, ProcessSpec};
use kyubi_source_process::{Error, Host, Limits};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

fn fixture(mode: &str) -> Option<(Host, Arc<Admission>)> {
    fixture_environment(mode, BTreeMap::new())
}
fn fixture_environment(
    mode: &str,
    environment: BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> Option<(Host, Arc<Admission>)> {
    let executable = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")?;
    let nz = |n| NonZeroUsize::new(n).unwrap();
    let limits = Limits {
        request_timeout_ms: NonZeroU64::new(3000).unwrap(),
        close_timeout_ms: NonZeroU64::new(1000).unwrap(),
        request_bytes: nz(4096),
        response_bytes: nz(4096),
        io_buffer_bytes: nz(17),
        channels: nz(8),
        values: nz(8),
        payload_bytes: nz(64),
        cursor_bytes: nz(128),
    };
    let package: InstalledAdapter=serde_json::from_value(serde_json::json!({
        "digest":"11".repeat(32),"bytes":1,"manifest":{
            "format_version":1,"id":"source-fixture","version":"1.0.0","publisher":"Fixture only",
            "contract":"source-v1","protocols":["fixture"],"platforms":["portable"],"resources":"signals","capabilities":["read","browse"],
            "setup":{"id":"source-fixture","label":"Fixture","description":"Not a network adapter",
                "fields":[{"id":"endpoint","label":"Endpoint","help":"Fixture","required":true,"max_bytes":128,"kind":{"type":"text"}}],"actions":[]},
            "entry":{"kind":"runtime","runtime":"fixture-python","artifact":"source.py","arguments":[]},
            "files":[{"path":"source.py","sha256":"22".repeat(32),"bytes":1}]
        }
    })).unwrap();
    let pool = Arc::new(Admission::new(nz(1)).unwrap());
    let host = Host::new(
        ProcessSpec {
            executable: PathBuf::from(executable),
            arguments: vec![
                "-I".into(),
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/source.py")
                    .into_os_string(),
                mode.into(),
            ],
            environment,
        },
        package,
        limits,
        pool.clone(),
    )
    .unwrap();
    Some((host, pool))
}
fn selected() -> WireChannel {
    WireChannel {
        protocol: WireProtocol {
            namespace: "fixture".into(),
            code: 4,
        },
        address: "channel:é".into(),
        encoding: "u64be".into(),
    }
}
fn settings() -> SetupDraft {
    SetupDraft {
        adapter: "source-fixture".into(),
        values: BTreeMap::from([("endpoint".into(), "fixture://local".into())]),
    }
}
async fn reaped(pool: &Admission) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while pool.available() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn real_source_process_has_bounded_lifecycle_exact_values_and_no_ambient_environment() {
    let Some((host, pool)) = fixture("valid") else {
        eprintln!("Set KYUBI_TEST_PLUGIN_PYTHON for real process conformance");
        return;
    };
    let mut session = host.start().await.unwrap();
    assert!(matches!(host.start().await, Err(Error::Admission(_))));
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    let (channels, next) = session.browse(None).await.unwrap();
    assert_eq!(channels, vec![selected()]);
    assert_eq!(next, None);
    let values = session.read().await.unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].payload, vec![255; 8]);
    assert_eq!(values[0].source_time_ms, Some(123));
    session.close().await.unwrap();
    assert_eq!(pool.available(), 1);
    assert!(matches!(session.read().await, Err(Error::Phase)));
}
#[tokio::test]
async fn bad_correlation_unknown_selection_encoding_and_oversize_frames_close_the_session() {
    for mode in [
        "correlation",
        "version",
        "unselected",
        "encoding",
        "payload",
        "oversize",
    ] {
        let Some((host, pool)) = fixture(mode) else {
            return;
        };
        let mut session = host.start().await.unwrap();
        session
            .open(
                DeviceId::new("device-1").unwrap(),
                settings(),
                vec![selected()],
            )
            .await
            .unwrap();
        assert!(session.read().await.is_err(), "{mode}");
        assert!(matches!(session.read().await, Err(Error::Phase)), "{mode}");
        reaped(&pool).await;
    }
}

#[tokio::test]
async fn repeated_updates_for_one_selected_channel_are_preserved_without_coalescing() {
    let Some((host, pool)) = fixture("repeat") else {
        return;
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    let values = session.read().await.unwrap();
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].payload, vec![255; 8]);
    assert_eq!(values[1].payload, vec![0; 8]);
    assert_eq!(values[1].source_time_ms, Some(124));
    session.close().await.unwrap();
    reaped(&pool).await;
}

#[tokio::test]
async fn close_reply_does_not_hide_an_unsuccessful_child_exit() {
    let Some((host, pool)) = fixture("exit") else {
        return;
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    assert!(matches!(session.close().await, Err(Error::Io)));
    assert!(matches!(session.read().await, Err(Error::Phase)));
    reaped(&pool).await;
}
#[tokio::test]
async fn cancelling_an_exchange_terminates_and_reaps_before_readmission() {
    let Some((host, pool)) = fixture("stall") else {
        return;
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(30), session.read())
            .await
            .is_err()
    );
    assert!(matches!(session.read().await, Err(Error::Phase)));
    reaped(&pool).await;
    drop(session);
    let replacement = host.start().await.unwrap();
    drop(replacement);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_drains_admitted_batch_before_shutdown_and_preserves_times() {
    use futures_util::StreamExt;
    use kyubi_core::{RunId, Source, SourceEvent};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("repeat") else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let first = events.next().await.unwrap().unwrap();
    let SourceEvent::Reading(first) = first else {
        panic!("expected admitted reading");
    };
    assert_eq!(first.payload.as_bytes(), &[255; 8]);
    assert_eq!(first.run, RunId::new(7));
    assert_eq!(first.t_origin.unwrap().get(), 123);
    stop.send(()).unwrap();
    let second = events.next().await.unwrap().unwrap();
    let SourceEvent::Reading(second) = second else {
        panic!("expected drained reading");
    };
    assert_eq!(second.payload.as_bytes(), &[0; 8]);
    assert_eq!(second.t_origin.unwrap().get(), 124);
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_rejects_bad_correlation_with_gap_and_terminal_error() {
    use futures_util::StreamExt;
    use kyubi_core::{GapCause, RunId, Source, SourceEvent};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("correlation") else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(std::future::pending()));
    assert!(
        matches!(events.next().await.unwrap().unwrap(),SourceEvent::Gap(gap) if gap.cause==GapCause::Disconnected)
    );
    assert!(events.next().await.unwrap().unwrap_err().is_terminal());
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_cancels_stalled_read_without_a_spurious_configuration_error() {
    use futures_util::StreamExt;
    use kyubi_core::{RunId, Source};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("stall") else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(tokio::time::sleep(Duration::from_millis(20))));
    assert!(
        tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .is_none()
    );
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_reconnects_after_real_child_exit_and_keeps_gap_evidence() {
    use futures_util::StreamExt;
    use kyubi_core::{GapCause, RunId, Source, SourceEvent};
    use kyubi_source_process::{Polling, ProcessSource};
    let dir = tempfile::tempdir().unwrap();
    let Some((host, pool)) = fixture_environment(
        "disconnect-once",
        BTreeMap::from([(
            "KYUBI_TEST_DISCONNECT_MARKER".into(),
            dir.path().join("marker").into_os_string(),
        )]),
    ) else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let mut gaps = 0;
    let mut errors = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.next().await.unwrap() {
                Ok(SourceEvent::Gap(gap)) => {
                    assert_eq!(gap.cause, GapCause::Disconnected);
                    gaps += 1;
                }
                Err(error) => {
                    assert!(!error.is_terminal());
                    errors += 1;
                }
                Ok(SourceEvent::Reading(reading)) => {
                    assert_eq!(reading.payload.as_bytes(), &[255; 8]);
                    break;
                }
                Ok(_) => panic!("unexpected event"),
            }
        }
    })
    .await
    .unwrap();
    assert!(
        gaps >= 2,
        "disconnect and recovered span must both be visible"
    );
    assert!(errors >= 1);
    stop.send(()).unwrap();
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_restart_emits_prior_reading_downtime_before_new_values() {
    use futures_util::StreamExt;
    use kyubi_core::{GapCause, RunId, Source, SourceEvent, TimestampMs};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("normal") else {
        return;
    };
    let device = DeviceId::new("device-1").unwrap();
    let channel = selected().source_channel(&device).unwrap().id();
    let prior = TimestampMs::new(123);
    let mut source = ProcessSource::new(
        host,
        device,
        settings(),
        vec![selected()],
        RunId::new(8),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap()
    .with_last_seen(BTreeMap::from([(channel, prior)]))
    .unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(std::future::ready(())));
    assert!(
        matches!(events.next().await.unwrap().unwrap(), SourceEvent::Gap(gap) if gap.cause == GapCause::Downtime && gap.last_seen == prior)
    );
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}
