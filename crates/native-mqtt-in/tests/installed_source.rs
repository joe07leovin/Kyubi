//! The installed MQTT source through the unchanged shared source suite: real install,
//! host resolution, sealed-through receipts and the WAL checks of the shared helper.
#![allow(clippy::unwrap_used)]
use kyubi_core::adapter_source::{WireChannel, WireProtocol};
use native_mqtt_in::package::DOCUMENTS;

#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in"));
    let mut simulator = std::process::Command::new(binary);
    simulator.arg("simulate");
    kyubi_push_source::installed_fixture::with_simulator(
        binary,
        |path, hash, bytes| {
            DOCUMENTS
                .manifest(path, hash, bytes)
                .map_err(|e| e.to_string())
        },
        simulator,
        vec![WireChannel {
            settings: Default::default(),
            protocol: WireProtocol {
                namespace: DOCUMENTS.policy().unwrap().namespace,
            },
            address: "plant/line1/pump3/speed".into(),
            encoding: "json".into(),
        }],
        std::num::NonZeroU64::new(100).unwrap(),
        |settings, endpoint| {
            let (host, port) = endpoint.rsplit_once(':').unwrap();
            for (key, value) in [
                ("host", host),
                ("port", port),
                ("tls", "false"),
                ("language", "topic-value.json"),
                ("topics", r#"["plant/#"]"#),
            ] {
                settings.values.insert(key.into(), value.into());
            }
        },
    )
    .await;
}
