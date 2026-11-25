//! The installed MQTT source through the unchanged shared source suite: real install,
//! host resolution, sealed-through receipts and the WAL checks of the shared helper.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_source::{WireChannel, WireProtocol};
use native_mqtt_in::package::DOCUMENTS;

#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in"));
    let mut simulator = std::process::Command::new(binary);
    simulator.arg("simulate");
    kyubi_push_source::installed_fixture::with_simulator(
        binary,
        |path, hash, bytes| DOCUMENTS.manifest(path, hash, bytes),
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

/// Kyubi joins a running Sparkplug edge node (DDATA only, never a birth; EXAMPLE names): the
/// installed package through the shared host suite (browse, chosen points, readings sealed
/// through the host's admission). A reading the host refuses fails it.
#[tokio::test(flavor = "multi_thread")]
async fn installed_sparkplug_ddata_without_births_passes_the_host() {
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in"));
    let mut simulator = std::process::Command::new(binary);
    simulator.args(["simulate", "--sparkplug-ddata"]);
    let channel = |address: &str| WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: DOCUMENTS.policy().unwrap().namespace,
        },
        address: address.into(),
        encoding: "json".into(),
    };
    kyubi_push_source::installed_fixture::with_simulator(
        binary,
        |path, hash, bytes| DOCUMENTS.manifest(path, hash, bytes),
        simulator,
        vec![
            channel("EXAMPLE/Edge2/Mixer/Area1/Tank1/Level"),
            channel("EXAMPLE/Edge2/Mixer/Area1/Tank1/Running"),
        ],
        std::num::NonZeroU64::new(100).unwrap(),
        |settings, endpoint| {
            let (host, port) = endpoint.rsplit_once(':').unwrap();
            for (key, value) in [
                ("host", host),
                ("port", port),
                ("tls", "false"),
                ("language", "sparkplug-b.json"),
                ("topics", r#"["spBv1.0/EXAMPLE/#"]"#),
            ] {
                settings.values.insert(key.into(), value.into());
            }
        },
    )
    .await;
}

/// Live settings through the shared host check: every live and reconnect field
/// changed while the installed package runs, on the same process, against two
/// loopback brokers; numbered readings are neither lost nor doubled.
#[tokio::test(flavor = "multi_thread")]
async fn live_settings_take_effect_on_the_running_package() {
    use kyubi_adapter_contract::adapter_capabilities::SourceDefinition;
    use kyubi_adapter_contract::connection_setup::SetupDraft;
    use kyubi_adapter_contract::installed_sources::{InstalledConnection, SourcePolicy};
    use native_mqtt_in::broker::{Broker, Options};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    let a = Arc::new(
        Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(1 << 20, 4096))
            .await
            .unwrap(),
    );
    let b = Arc::new(
        Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(1 << 20, 4096))
            .await
            .unwrap(),
    );
    let directory = tempfile::tempdir().unwrap();
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in"));
    let installation = kyubi_source_conformance::conformance::install_native(
        directory.path(),
        binary,
        |path, hash, bytes| DOCUMENTS.manifest(path, hash, bytes),
    )
    .unwrap();
    let declaration = installation.package.manifest.setup.clone();
    let mut settings = declaration.initial_draft().unwrap();
    for (key, value) in [
        ("host", "127.0.0.1".to_owned()),
        ("port", a.address().port().to_string()),
        ("tls", "false".into()),
        ("language", "topic-value.json".into()),
        ("topics", r#"["plant/#"]"#.into()),
        ("client_id_prefix", "kyubi-live-a-".into()),
    ] {
        settings.values.insert(key.into(), value);
    }
    let address = "plant/line1/pump3/speed";
    let mut policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    policy.interval_ms = std::num::NonZeroU64::new(20).unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: "live-mqtt".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![WireChannel {
                settings: Default::default(),
                protocol: WireProtocol {
                    namespace: DOCUMENTS.policy().unwrap().namespace,
                },
                address: address.into(),
                encoding: "json".into(),
            }],
            policy,
        },
        runtime_profile: None,
        security: kyubi_config::bootstrap_policy().unwrap().security,
    };
    let factory = kyubi_source_conformance::conformance::installed_factory(
        installation.state.clone(),
        kyubi_core::EdgeId::new("live-settings-fixture").unwrap(),
        kyubi_config::bootstrap_policy().unwrap(),
    );
    // The producer publishes to the broker the settings name, in their
    // language; when a new connection follows it first waits for a client
    // subscribed there that it has not published to before.
    let known: Arc<Mutex<std::collections::BTreeSet<String>>> = Arc::default();
    let produce = {
        let (a, b) = (a.clone(), b.clone());
        move |settings: &SetupDraft, range: std::ops::Range<u64>, fresh: bool| {
            let settings = settings.clone();
            let broker = if settings.values["port"] == a.address().port().to_string() {
                a.clone()
            } else {
                b.clone()
            };
            let known = known.clone();
            Box::pin(async move {
                let prefix = settings.values["client_id_prefix"].clone();
                let until = tokio::time::Instant::now() + Duration::from_secs(10);
                let subscribed = || -> Vec<String> {
                    broker
                        .stats()
                        .into_iter()
                        .filter(|(id, s)| id.starts_with(&prefix) && !s.filters.is_empty())
                        .map(|(id, _)| id)
                        .collect()
                };
                while fresh
                    && subscribed()
                        .iter()
                        .all(|id| known.lock().unwrap().contains(id))
                {
                    assert!(
                        tokio::time::Instant::now() < until,
                        "package never subscribed at its broker"
                    );
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                known.lock().unwrap().extend(subscribed());
                let language = native_mqtt_in::package::language(
                    &settings.values["language"],
                    &DOCUMENTS.policy().unwrap(),
                )
                .unwrap();
                let encoder = language.language();
                let messages: Vec<(String, Vec<u8>, i64)> = range
                    .map(|n| {
                        let model = kyubi_clr::profile::Model {
                            key: address.into(),
                            value: serde_json::value::RawValue::from_string(n.to_string()).unwrap(),
                            time_ms: None,
                            quality: None,
                            unit: None,
                            status: None,
                        };
                        let wire = encoder.encode_all(&[model]).unwrap();
                        (wire.path, wire.bytes, 0)
                    })
                    .collect();
                native_mqtt_in::recording::publish(
                    broker.address(),
                    &native_mqtt_in::package::client_id("kyubi-live-pub-"),
                    &messages,
                    native_mqtt_in::recording::Speed::Max,
                    DOCUMENTS.policy().unwrap().pace(),
                )
                .await
                .unwrap();
            }) as kyubi_core::BoxFuture<'static, ()>
        }
    };
    let fixture = kyubi_source_conformance::conformance::LiveFixture {
        changes: [
            ("language", "uns-json.json".to_owned()),
            ("accept_retained", "false".into()),
            ("empty_subscription_ms", "60000".into()),
            ("host", "localhost".into()),
            ("port", b.address().port().to_string()),
            ("ca_file", "/nonexistent/ca.pem".into()),
            ("allow_plain_text", "true".into()),
            ("plain_text_reason", "loopback simulator".into()),
            ("virtual_host", "site-a".into()),
            ("client_id_prefix", "kyubi-live-b-".into()),
            ("topics", r#"["plant/#","site/#"]"#.into()),
            ("qos", "0".into()),
            ("clean_session", "false".into()),
        ]
        .into_iter()
        .map(|(f, v)| (f.to_owned(), v))
        .collect(),
        not_exercised: vec![(
            "tls".into(),
            "needs a TLS broker; the loopback simulator speaks plain text".into(),
        )],
        produce: Box::new(produce),
        number: Box::new(|payload| {
            let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
            value["value"].as_u64()
        }),
        per_step: 25,
        deadline: Duration::from_secs(20),
    };
    kyubi_source_conformance::conformance::exercise_live_settings(&factory, &definition, fixture)
        .await;
}

/// Choosing points before anything is applied: the installed package, given only the set-up
/// draft's settings and no chosen channels, browses a broker and lists what is published.
#[tokio::test(flavor = "multi_thread")]
async fn browse_of_draft_settings_lists_published_points() {
    use kyubi_adapter_contract::adapter_capabilities::{BrowseFactory, SourceDefinition};
    use kyubi_adapter_contract::installed_sources::{InstalledConnection, SourcePolicy};
    use native_mqtt_in::broker::{Broker, Options};
    use std::time::Duration;
    let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(1 << 20, 4096))
        .await
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_native-mqtt-in"));
    let installation = kyubi_source_conformance::conformance::install_native(
        directory.path(),
        binary,
        |path, hash, bytes| DOCUMENTS.manifest(path, hash, bytes),
    )
    .unwrap();
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    for (key, value) in [
        ("host", "127.0.0.1".to_owned()),
        ("port", broker.address().port().to_string()),
        ("tls", "false".into()),
        ("language", "topic-value.json".into()),
        ("topics", r#"["plant/#"]"#.into()),
        ("client_id_prefix", "kyubi-browse-".into()),
    ] {
        settings.values.insert(key.into(), value);
    }
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: "draft-mqtt".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![],
            policy: toml::from_str::<SourcePolicy>(kyubi_config::installed_sources::DEFAULTS)
                .unwrap(),
        },
        runtime_profile: None,
        security: kyubi_config::bootstrap_policy().unwrap().security,
    };
    let factory = kyubi_source_conformance::conformance::installed_factory(
        installation.state.clone(),
        kyubi_core::EdgeId::new("browse-fixture").unwrap(),
        kyubi_config::bootstrap_policy().unwrap(),
    );
    // Publish while the browse listens.
    let address = broker.address();
    let publisher = tokio::spawn(async move {
        let language =
            native_mqtt_in::package::language("topic-value.json", &DOCUMENTS.policy().unwrap())
                .unwrap();
        let encoder = language.language();
        for n in 0..40_u64 {
            let model = kyubi_clr::profile::Model {
                key: "plant/line1/pump3/speed".into(),
                value: serde_json::value::RawValue::from_string(n.to_string()).unwrap(),
                time_ms: None,
                quality: None,
                unit: None,
                status: None,
            };
            let wire = encoder.encode_all(&[model]).unwrap();
            let _ = native_mqtt_in::recording::publish(
                address,
                &native_mqtt_in::package::client_id("kyubi-browse-pub-"),
                &[(wire.path, wire.bytes, 0)],
                native_mqtt_in::recording::Speed::Max,
                DOCUMENTS.policy().unwrap().pace(),
            )
            .await;
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    });
    let mut browse = factory.browse(&definition).await.unwrap();
    let page = browse.page(None).await.unwrap();
    browse.close().await.unwrap();
    publisher.abort();
    let addresses: Vec<String> = page
        .channels
        .iter()
        .map(|(_, named)| named.channel.address.clone())
        .collect();
    assert!(
        addresses.iter().any(|a| a == "plant/line1/pump3/speed"),
        "{addresses:?}"
    );
}
