//! Adapter-owned simulator rehearsal. No qualification when fixture variables are absent.
#![allow(clippy::unwrap_used)]
use futures_util::StreamExt;
use kyubi_adapter_contract::{
    adapter::InstalledAdapter,
    adapter_source::{WireChannel, WireProtocol},
    connection_setup::SetupDraft,
};
use kyubi_core::{DeviceId, RunId, Source, SourceEvent};
use kyubi_process::{Admission, ProcessSpec};
use kyubi_source_process::{Host, Limits, Polling, ProcessSource};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::Arc,
};

#[tokio::test]
async fn actual_plc4x_modbus_driver_through_rust_host_matches_independent_register() {
    let Some(receipt_path) = std::env::var_os("KYUBI_PLC4X_RECEIPT") else {
        eprintln!("NOT QUALIFIED: explicit PLC4X simulator fixture is not configured");
        return;
    };
    let receipt: InstalledAdapter =
        serde_json::from_slice(&std::fs::read(receipt_path).unwrap()).unwrap();
    let docker = PathBuf::from(std::env::var_os("KYUBI_PLC4X_DOCKER").unwrap());
    let jar = PathBuf::from(std::env::var_os("KYUBI_PLC4X_JAR").unwrap());
    let network = std::env::var("KYUBI_PLC4X_NETWORK").unwrap();
    let image = std::env::var("KYUBI_PLC4X_IMAGE").unwrap();
    let container = std::env::var("KYUBI_PLC4X_CONTAINER").unwrap();
    let nz = |n| NonZeroUsize::new(n).unwrap();
    let pool = Arc::new(Admission::new(nz(1)).unwrap());
    let host = Host::new(
        ProcessSpec {
            executable: docker,
            arguments: vec![
                "run".into(),
                "--rm".into(),
                "-i".into(),
                "--name".into(),
                container.into(),
                "--network".into(),
                network.into(),
                "--mount".into(),
                format!(
                    "type=bind,source={},target=/bridge.jar,readonly",
                    jar.display()
                )
                .into(),
                "--entrypoint".into(),
                "java".into(),
                image.into(),
                "-jar".into(),
                "/bridge.jar".into(),
                "--request-bytes".into(),
                "65536".into(),
                "--reply-bytes".into(),
                "65536".into(),
                "--json-depth".into(),
                "32".into(),
            ],
            environment: BTreeMap::new(),
            checked: Vec::new(),
        },
        receipt,
        Limits {
            request_timeout_ms: NonZeroU64::new(20000).unwrap(),
            close_timeout_ms: NonZeroU64::new(10000).unwrap(),
            request_bytes: nz(65536),
            response_bytes: nz(65536),
            io_buffer_bytes: nz(4096),
            channels: nz(8),
            values: nz(8),
            payload_bytes: nz(64),
            cursor_bytes: nz(128),
        },
        pool.clone(),
    )
    .unwrap();
    let channel = WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: "modbus-tcp".into(),
        },
        address: "4x00001:UINT".into(),
        encoding: "u16be".into(),
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("plc4x-modbus-fixture").unwrap(),
            SetupDraft {
                adapter: "kyubi-plc4x-java".into(),
                values: BTreeMap::from([
                    (
                        "endpoint".into(),
                        "modbus-tcp://kyubi-modbus-fixture:1502?request-timeout=5000".into(),
                    ),
                    ("request_timeout_ms".into(), "5000".into()),
                ]),
            },
            vec![channel.clone()],
        )
        .await
        .unwrap();
    for _ in 0..3 {
        let samples = session.read().await.unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].channel, channel);
        assert_eq!(samples[0].payload, 42_u16.to_be_bytes());
        assert_eq!(
            samples[0].quality,
            Some(kyubi_core::QualityClass::Good.code())
        );
        assert_eq!(samples[0].source_time_ms, None);
    }
    session.close().await.unwrap();
    assert_eq!(pool.available(), 1);
    // A fresh process also feeds the same Source port used by collector workers.
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("plc4x-modbus-fixture").unwrap(),
        SetupDraft {
            adapter: "kyubi-plc4x-java".into(),
            values: BTreeMap::from([
                (
                    "endpoint".into(),
                    "modbus-tcp://kyubi-modbus-fixture:1502?request-timeout=5000".into(),
                ),
                ("request_timeout_ms".into(), "5000".into()),
            ]),
        },
        vec![channel],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
            outage_heartbeat_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let SourceEvent::Reading(reading) = events.next().await.unwrap().unwrap() else {
        panic!("expected independently checked register reading");
    };
    assert_eq!(reading.payload.as_bytes(), &42_u16.to_be_bytes());
    assert_eq!(reading.run, RunId::new(7));
    assert_eq!(reading.t_origin, None);
    stop.send(()).unwrap();
    assert!(events.next().await.is_none());
    drop(events);
    assert_eq!(pool.available(), 1);
}
