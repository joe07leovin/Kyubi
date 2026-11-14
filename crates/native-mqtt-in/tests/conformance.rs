//! The unchanged shared source suite against the loopback broker fixture.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter_capabilities::SourceDefinition,
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};

/// Start the package's own simulator process and return its endpoint.
async fn simulator() -> (tokio::process::Child, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_native-mqtt-in"))
        .args(["--simulate", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = lines.next_line().await.unwrap().unwrap();
    let endpoint = ready.strip_prefix("READY ").unwrap().to_owned();
    (child, endpoint)
}

#[tokio::test(flavor = "multi_thread")]
async fn mqtt_in_passes_unchanged_shared_suite() {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in")),
        native_mqtt_in::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let (_simulator, endpoint) = simulator().await;
    let (host, port) = endpoint.rsplit_once(':').unwrap();
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("host".into(), host.into());
    settings.values.insert("port".into(), port.into());
    settings
        .values
        .insert("client_id".into(), "conformance".into());
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = std::num::NonZeroU64::new(50).unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: "mqtt-in".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![
                native_mqtt_in::channel(native_mqtt_in::FIXTURE_TOPICS[0], "utf8").unwrap(),
                native_mqtt_in::channel(native_mqtt_in::FIXTURE_TOPICS[1], "json").unwrap(),
            ],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"mqtt-in-fixture","definition":definition,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
}

#[test]
fn wildcard_or_undeclared_encoding_is_refused() {
    use kyubi_mqtt_subscribe::source::Protocol;
    let mqtt = native_mqtt_in::Mqtt::load().unwrap();
    let settings = native_mqtt_in::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    for (topic, encoding) in [
        ("plant/+", "bytes"),
        ("plant/#", "bytes"),
        ("plant", "f64be"),
    ] {
        let channel = native_mqtt_in::channel(topic, encoding).unwrap();
        assert!(mqtt.filters(&settings, &[channel]).is_err(), "{topic}");
    }
    let channel = native_mqtt_in::channel("plant/line1", "bytes").unwrap();
    assert_eq!(
        mqtt.filters(&settings, &[channel]).unwrap(),
        vec!["plant/line1".to_owned()]
    );
}

#[test]
fn a_value_that_does_not_fit_its_encoding_is_kept_as_bytes() {
    use kyubi_core::adapter_source::WireEvent;
    use kyubi_mqtt_subscribe::source::Protocol;
    let mqtt = native_mqtt_in::Mqtt::load().unwrap();
    let settings = native_mqtt_in::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    let selected = native_mqtt_in::channel("plant/a", "json").unwrap();
    let mut decoder = mqtt.decoder(&settings, std::slice::from_ref(&selected));
    let mut out = std::collections::VecDeque::new();
    let mut message =
        rumqttc::Publish::new("plant/a", rumqttc::QoS::AtMostOnce, b"{not json".to_vec());
    message.retain = true;
    decoder.accept(message, &mut out);
    decoder.accept(
        rumqttc::Publish::new("plant/a", rumqttc::QoS::AtMostOnce, b"{\"v\":1}".to_vec()),
        &mut out,
    );
    let events: Vec<_> = out.into_iter().collect();
    assert_eq!(events.len(), 2);
    let WireEvent::Reading {
        selected: s,
        sample,
    } = &events[0]
    else {
        panic!("reading expected");
    };
    assert_eq!(s, &selected);
    assert_eq!(sample.channel.encoding, "bytes");
    assert_eq!(sample.payload, b"{not json");
    assert_eq!(sample.status, Some(native_mqtt_in::RETAINED));
    let WireEvent::Reading { sample, .. } = &events[1] else {
        panic!("reading expected");
    };
    assert_eq!(sample.channel.encoding, "json");
    assert_eq!(sample.status, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    conformance::qualify_replay_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in")),
        native_mqtt_in::manifest,
        &root.join("connectors/native-mqtt-in/smoke.toml"),
        "mqtt-in",
    )
    .await;
}
