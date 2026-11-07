//! Adapter declaration defaults, validation and discovery consumer options.
#![allow(clippy::unwrap_used)] // Disposable, valid-by-construction test fixtures.
use kyubi_connectors::opcua::{OpcUaDevice, SetupBrowse};

fn declared_options() -> std::collections::BTreeMap<String, String> {
    let declaration: toml::Value =
        toml::from_str(kyubi_connectors::opcua::SETUP_DECLARATION).unwrap();
    declaration["adapter"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|field| {
            Some((
                field["id"].as_str()?.into(),
                field.get("default")?.as_str()?.into(),
            ))
        })
        .collect()
}

#[test]
fn read_limits_roundtrip_validate_and_keep_omitted_legacy_defaults() {
    use kyubi_connectors::opcua::{ReadLimits, SetupOptions, SetupTuning};
    let defaults = ReadLimits::default();
    assert_eq!(defaults.source_output_capacity.get(), 256);
    assert_eq!(defaults.source_control_capacity.get(), 64);
    assert_eq!(defaults.monitored_items_per_call.get(), 500);
    assert_eq!(defaults.history_tags_per_read.get(), 500);
    assert_eq!(defaults.max_notifications_per_publish.get(), 1000);
    defaults.validate().unwrap();
    let mut values = declared_options();
    for (key, value) in [
        ("source_output_capacity", "1"),
        ("source_control_capacity", "2"),
        ("monitored_items_per_call", "3"),
        ("history_tags_per_read", "4"),
        ("max_notifications_per_publish", "7"),
    ] {
        values.insert(key.into(), value.into());
    }
    let options = SetupOptions::from_settings(&values).unwrap();
    let tuning: SetupTuning = toml::from_str(&toml::to_string(&options.tuning).unwrap()).unwrap();
    let device = tuning
        .apply(OpcUaDevice::builder("limits", "opc.tcp://localhost:4840"))
        .build()
        .unwrap();
    assert_eq!(device.read_limits.source_output_capacity.get(), 1);
    assert_eq!(device.read_limits.source_control_capacity.get(), 2);
    assert_eq!(device.read_limits.monitored_items_per_call.get(), 3);
    assert_eq!(device.read_limits.history_tags_per_read.get(), 4);
    assert_eq!(device.read_limits.max_notifications_per_publish.get(), 7);
    let declaration: toml::Value =
        toml::from_str(kyubi_connectors::opcua::SETUP_DECLARATION).unwrap();
    let summary = device.read_limits.summary();
    for key in [
        "source_output_capacity",
        "source_control_capacity",
        "monitored_items_per_call",
        "history_tags_per_read",
        "max_notifications_per_publish",
    ] {
        let field = declaration["adapter"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["id"].as_str() == Some(key))
            .unwrap();
        assert!(
            summary.lines().any(|line| line
                == format!(
                    "{}: {} {}",
                    field["label"].as_str().unwrap(),
                    values[key],
                    field["kind"]["unit"].as_str().unwrap()
                )),
            "review uses the owned label/unit for {key}"
        );
    }
    let partial: ReadLimits = toml::from_str("source_output_capacity = 1").unwrap();
    assert_eq!(
        partial.source_control_capacity,
        defaults.source_control_capacity
    );
    assert!(toml::from_str::<ReadLimits>("unknown = 1").is_err());
    for key in [
        "source_output_capacity",
        "source_control_capacity",
        "monitored_items_per_call",
        "history_tags_per_read",
        "max_notifications_per_publish",
    ] {
        assert!(toml::from_str::<ReadLimits>(&format!("{key} = 0")).is_err());
        let mut invalid = values.clone();
        invalid.insert(key.into(), "".into());
        assert!(
            SetupOptions::from_settings(&invalid).is_err(),
            "no fallback for {key}"
        );
    }
    let mut impossible = defaults;
    impossible.source_output_capacity =
        std::num::NonZeroUsize::new(tokio::sync::Semaphore::MAX_PERMITS + 1).unwrap();
    assert!(impossible.validate().is_err());
    assert!(
        OpcUaDevice::builder("bad", "opc.tcp://localhost:4840")
            .read_limits(impossible)
            .build()
            .is_err()
    );
    let legacy: SetupTuning = toml::from_str("").unwrap();
    assert!(legacy.read_limits.is_none());
    assert!(toml::to_string(&legacy).unwrap().is_empty());
}

#[test]
fn operating_policy_roundtrip_uses_declared_fields_and_rejects_cross_field_failures() {
    use kyubi_connectors::opcua::{ReadLimits, SetupOptions};
    use std::time::Duration;
    let mut values = declared_options();
    for (key, value) in [
        ("certificate_check_interval_ms", "200"),
        ("certificate_warning_days", "7"),
        ("subscription_keep_alive_count", "3"),
        ("channel_queue_cap", "41"),
        ("browse_references_per_node", "13"),
        ("browse_nodes_per_request", "2"),
        ("browse_supertype_depth", "2"),
        ("history_retry_count", "2"),
        ("session_probe_divisor", "4"),
        ("minimum_dead_session_ms", "500"),
        ("minimum_probe_interval_ms", "100"),
        ("browse_exclude_namespace_zero", "true"),
        ("mapping_exclude_namespace_zero", "false"),
        ("stall_publish_margin", "2"),
        ("stall_windows_before_resubscribe", "3"),
        ("dead_session_ms", "1000"),
    ] {
        values.insert(key.into(), value.into());
    }
    let options = SetupOptions::from_settings(&values).unwrap();
    let mut document: toml::Table = toml::from_str(
        r#"id = "policy"
endpoint = "opc.tcp://localhost:4840"
security = { mode = "none", acknowledge_insecure = true }
"#,
    )
    .unwrap();
    options.apply_to_document(&mut document).unwrap();
    let reopened = SetupOptions::values_from_document(&document).unwrap();
    for (key, value) in &values {
        assert_eq!(reopened.get(key), Some(value), "reopen {key}");
    }
    let encoded = toml::to_string(&document).unwrap();
    let fixture = format!(
        "[[opcua.device]]\n{}",
        encoded.replace("\n[", "\n[opcua.device.")
    );
    #[derive(serde::Deserialize)]
    struct Fixture {
        opcua: kyubi_connectors::opcua::OpcUaSection,
    }
    let fixture: Fixture = toml::from_str(&fixture).unwrap();
    let device = fixture.opcua.validate().unwrap().devices.remove(0);
    let policy = device.read_limits;
    assert_eq!(
        policy.certificate_check_interval(),
        Duration::from_millis(200)
    );
    assert_eq!(policy.certificate_warning(), Duration::from_secs(7 * 86400));
    assert_eq!(
        policy.probe_interval(device.timeouts.dead_session).unwrap(),
        Duration::from_millis(250)
    );
    let browse = policy.browse_options();
    assert_eq!(browse.references_per_node.get(), 13);
    assert_eq!(browse.nodes_per_request.get(), 2);
    assert!(browse.exclude_namespace_zero);
    assert!(!policy.mapping_exclude_namespace_zero);
    assert_eq!(policy.browse_supertype_depth.get(), 2);
    assert_eq!(policy.history_retry_count.get(), 2);
    assert_eq!(policy.channel_queue_cap.get(), 41);
    assert_eq!(policy.stall_windows_before_resubscribe.get(), 3);
    assert_eq!(
        policy.stall_window(Duration::from_millis(250), Duration::from_secs(1), None),
        Duration::from_millis(1250)
    );
    assert_eq!(
        policy.stall_window(
            Duration::from_millis(250),
            Duration::from_secs(1),
            Some((Duration::from_millis(500), 10))
        ),
        Duration::from_secs(6)
    );
    assert_eq!(
        policy.stall_window(
            Duration::from_millis(1),
            Duration::from_secs(1),
            Some((Duration::from_millis(1), 1))
        ),
        Duration::from_secs(1)
    );
    for (key, invalid) in [
        ("stall_windows_before_resubscribe", "1"),
        ("subscription_keep_alive_count", "1431655766"),
        ("minimum_probe_interval_ms", "251"),
        ("minimum_dead_session_ms", "1001"),
    ] {
        let mut bad = values.clone();
        bad.insert(key.into(), invalid.into());
        let rejected = SetupOptions::from_settings(&bad).and_then(|o| {
            o.tuning
                .apply(OpcUaDevice::builder("bad", "opc.tcp://localhost:4840"))
                .build()
                .map_err(|e| e.to_string())
        });
        assert!(rejected.is_err(), "reject {key}");
    }
    let invalid: ReadLimits = toml::from_str("stall_windows_before_resubscribe = 1").unwrap();
    assert!(invalid.validate().is_err());
}

#[test]
fn per_device_tuning_roundtrips_and_reaches_every_existing_consumer_option() {
    use kyubi_connectors::opcua::{DeliveryQueueSize, SetupOptions, SetupTuning};
    use std::time::Duration;
    let mut values = declared_options();
    for (key, value) in [
        ("publishing_interval_ms", "250"),
        ("subscription_lifetime_s", "120"),
        ("reconnect_initial_ms", "750"),
        ("reconnect_max_ms", "45000"),
        ("reconnect_jitter_percent", "25"),
        ("connect_timeout_ms", "1500"),
        ("session_timeout_ms", "4500"),
        ("subscription_close_timeout_ms", "2500"),
        ("session_close_ms", "750"),
        ("dead_session_ms", "5000"),
        ("gap_heartbeat_s", "7"),
        ("delivery_queue_max_mib", "3"),
        ("delivery_queue_size", "64"),
    ] {
        values.insert(key.into(), value.into());
    }
    let options = SetupOptions::from_settings(&values).unwrap();
    let encoded = toml::to_string(&options.tuning).unwrap();
    let tuning: SetupTuning = toml::from_str(&encoded).unwrap();
    assert_eq!(tuning, options.tuning);
    let device = tuning
        .apply(
            options
                .browse
                .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")),
        )
        .build()
        .unwrap();
    assert_eq!(device.publishing_interval, Duration::from_millis(250));
    assert_eq!(device.subscription_lifetime_count, 480);
    assert_eq!(device.reconnect.initial, Duration::from_millis(750));
    assert_eq!(device.reconnect.max, Duration::from_millis(45000));
    assert_eq!(device.reconnect.jitter.fraction(), 0.25);
    assert_eq!(device.timeouts.connect, Duration::from_millis(1500));
    assert_eq!(device.timeouts.session, Duration::from_millis(4500));
    assert_eq!(device.timeouts.close, Duration::from_millis(2500));
    assert_eq!(device.timeouts.session_close, Duration::from_millis(750));
    assert_eq!(device.timeouts.dead_session, Duration::from_millis(5000));
    assert_eq!(device.gap_heartbeat, Duration::from_secs(7));
    assert_eq!(device.delivery_queue_max_bytes.get(), 3 * 1024 * 1024);
    assert!(
        matches!(device.delivery_queue_size, DeliveryQueueSize::Configured(size) if size.get() == 64)
    );
    values.insert("delivery_queue_size".into(), String::new());
    let options = SetupOptions::from_settings(&values).unwrap();
    let device = options
        .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
        .build()
        .unwrap();
    assert!(matches!(
        device.delivery_queue_size,
        DeliveryQueueSize::FromServer
    ));
}

#[test]
fn tuning_uses_existing_cross_field_validator_and_rejects_unknown_persisted_keys() {
    use kyubi_connectors::opcua::{SetupOptions, SetupTuning};
    for (key, value) in [
        ("publishing_interval_ms", "0"),
        ("reconnect_initial_ms", "50000"),
        ("reconnect_jitter_percent", "101"),
        ("session_close_ms", "99"),
        ("dead_session_ms", "999"),
        ("delivery_queue_size", "1"),
        ("delivery_queue_max_mib", "9223372036854775807"),
    ] {
        let mut values = declared_options();
        values.insert(key.into(), value.into());
        let options = SetupOptions::from_settings(&values).unwrap();
        assert!(
            options
                .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
                .build()
                .is_err(),
            "{key}"
        );
    }
    assert!(toml::from_str::<SetupTuning>("password = 'private-marker'").is_err());
    assert!(toml::from_str::<SetupTuning>("[timeouts]\nconnect_ms = 1").is_err());
    let mut values = declared_options();
    values.insert("password".into(), "private-marker".into());
    assert!(
        !SetupOptions::from_settings(&values)
            .err()
            .unwrap()
            .contains("private-marker")
    );
}

#[test]
fn delivery_sizing_options_roundtrip_without_shared_host_fields() {
    use kyubi_connectors::opcua::{SetupOptions, SetupTuning};
    let mut values = declared_options();
    values.insert("delivery_queue_min_values".into(), "96".into());
    values.insert("delivery_queue_publish_margin".into(), "6".into());
    let options = SetupOptions::from_settings(&values).unwrap();
    let text = toml::to_string(&options.tuning).unwrap();
    let tuning: SetupTuning = toml::from_str(&text).unwrap();
    let device = tuning
        .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
        .build()
        .unwrap();
    assert_eq!(device.initial_delivery_queue_size().get(), 96);
    assert_eq!(device.delivery_queue_policy.minimum(40).get(), 240);
    let old: SetupTuning = toml::from_str("").unwrap();
    assert!(old.is_empty());
    assert!(toml::to_string(&old).unwrap().is_empty());
    for key in ["delivery_queue_min_values", "delivery_queue_publish_margin"] {
        values.insert(key.into(), "0".into());
        let options = SetupOptions::from_settings(&values).unwrap();
        assert!(
            options
                .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
                .build()
                .is_err()
        );
        values.insert(key.into(), "96".into());
    }
}

#[test]
fn history_policy_retains_legacy_defaults_and_explicit_host_context() {
    use kyubi_connectors::opcua::{BackfillSettings, HistoryReadPolicy, SetupOptions, SetupTuning};
    use std::time::Duration;
    let old = BackfillSettings::default();
    assert_eq!(old.emitted_key_capacity.get(), 100000);
    assert_eq!(old.chunk_values.get(), 1000);
    assert_eq!(old.max_requests_per_s.get(), 2);
    assert_eq!(old.max_values_per_chunk.get(), 1000000);
    assert_eq!(old.retry_after, Duration::from_secs(60));
    assert_eq!(old.pause_poll, Duration::from_millis(250));
    assert_eq!(old.request_timeout, Duration::from_secs(10));
    assert_eq!(old.overall_timeout, Duration::from_secs(300));
    let mut values = declared_options();
    for (key, value) in [
        ("history_emitted_key_capacity", "2"),
        ("history_chunk_values", "17"),
        ("history_max_requests_per_s", "4"),
        ("history_max_values_per_chunk", "47"),
        ("history_retry_after_ms", "750"),
        ("history_pause_poll_ms", "5"),
        ("history_request_timeout_ms", "11"),
        ("history_overall_timeout_ms", "29"),
    ] {
        values.insert(key.into(), value.into());
    }
    let options = SetupOptions::from_settings(&values).unwrap();
    let text = toml::to_string(&options.tuning).unwrap();
    let tuning: SetupTuning = toml::from_str(&text).unwrap();
    let device = tuning
        .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
        .build()
        .unwrap();
    let plan = kyubi_core::BackfillConfig {
        max_age: Duration::from_secs(123),
        ..Default::default()
    };
    let settings = device.history.settings(plan, Duration::from_millis(3));
    assert_eq!(settings.plan.max_age, Duration::from_secs(123));
    assert_eq!(settings.dedupe_skew, Duration::from_millis(3));
    assert_eq!(settings.emitted_key_capacity.get(), 2);
    assert_eq!(settings.chunk_values.get(), 17);
    assert_eq!(settings.max_requests_per_s.get(), 4);
    assert_eq!(settings.max_values_per_chunk.get(), 47);
    assert_eq!(settings.retry_after, Duration::from_millis(750));
    assert_eq!(settings.pause_poll, Duration::from_millis(5));
    assert_eq!(settings.request_timeout, Duration::from_millis(11));
    assert_eq!(settings.overall_timeout, Duration::from_millis(29));
    for field in [
        "chunk_values",
        "max_requests_per_s",
        "max_values_per_chunk",
        "retry_after_ms",
        "pause_poll_ms",
        "request_timeout_ms",
        "overall_timeout_ms",
        "emitted_key_capacity",
    ] {
        assert!(
            toml::from_str::<HistoryReadPolicy>(&format!("{field} = 0")).is_err(),
            "{field}"
        );
    }
    let partial: HistoryReadPolicy = toml::from_str("chunk_values = 17").unwrap();
    assert_eq!(partial.chunk_values.get(), 17);
    assert_eq!(partial.max_requests_per_s.get(), 2);
    assert!(toml::from_str::<HistoryReadPolicy>("unknown_budget = 1").is_err());
    let legacy: SetupTuning = toml::from_str("").unwrap();
    assert!(legacy.history.is_none());
    assert!(toml::to_string(&legacy).unwrap().is_empty());
}

/// Explicitly configured secured simulator rehearsal; no endpoint is used when unset.
#[tokio::test]
async fn live_reviewed_delivery_policy_sizes_the_reopened_subscription() {
    use futures_core::Stream;
    use kyubi_connectors::opcua::{DeviceSubscription, OpcUaSection, ReadOnlySession};
    use kyubi_core::{EdgeId, RunId, SourceEvent};
    use serde::Deserialize;
    use std::{future::poll_fn, pin::Pin, sync::Arc, time::Duration};
    let Some(file) = std::env::var_os("KYUBI_TEST_DELIVERY_POLICY_CONFIG") else {
        return;
    };
    #[derive(Deserialize)]
    struct Fixture {
        edge: Edge,
        opcua: OpcUaSection,
    }
    #[derive(Deserialize)]
    struct Edge {
        id: String,
    }
    let text = std::fs::read_to_string(file).unwrap();
    let fixture: Fixture = toml::from_str(&text).unwrap();
    let devices = fixture.opcua.validate().unwrap();
    assert_eq!(devices.devices.len(), 1);
    let device = &devices.devices[0];
    assert_eq!(device.delivery_queue_policy.minimum_values().get(), 128);
    assert_eq!(device.delivery_queue_policy.publish_margin().get(), 6);
    let edge = EdgeId::new(fixture.edge.id).unwrap();
    let (session, mut events) = ReadOnlySession::connect(device, &edge).await.unwrap();
    let (ready, mut connected) = tokio::sync::mpsc::channel(1);
    let poller = tokio::spawn(async move {
        while let Some(event) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
            if matches!(event, Ok(opcua::client::SessionPollResult::Reconnected(_))) {
                let _ = ready.try_send(());
            }
        }
    });
    assert!(
        tokio::time::timeout(Duration::from_secs(15), connected.recv())
            .await
            .unwrap()
            .is_some()
    );
    let mut subscription = DeviceSubscription::create(
        &session,
        device,
        RunId::new(1),
        Arc::new(kyubi_connectors::SystemClock::new()),
        &Default::default(),
    )
    .await
    .unwrap();
    assert!(subscription.rejected().is_empty());
    assert_eq!(subscription.delivery_queue_capacity(), 128);
    let event = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let event = subscription.next().await.unwrap();
            if matches!(event, SourceEvent::Reading(_)) {
                break event;
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(event, SourceEvent::Reading(_)));
    subscription.delete(&session).await.unwrap();
    session.close().await.unwrap();
    tokio::time::timeout(Duration::from_secs(15), poller)
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn declared_defaults_and_explicit_options_reach_the_device() {
    let defaults = SetupBrowse::from_settings(&Default::default()).unwrap();
    let declaration: toml::Value =
        toml::from_str(kyubi_connectors::opcua::SETUP_DECLARATION).unwrap();
    let fields = declaration["adapter"]["fields"].as_array().unwrap();
    for (key, actual) in [
        ("browse_root", defaults.root),
        ("browse_max_depth", defaults.max_depth.to_string()),
        ("browse_max_nodes", defaults.max_nodes.to_string()),
    ] {
        assert_eq!(
            fields
                .iter()
                .find(|field| field["id"].as_str() == Some(key))
                .unwrap()["default"]
                .as_str(),
            Some(actual.as_str())
        );
    }
    let settings = [
        ("browse_root".into(), "i=84".into()),
        ("browse_max_depth".into(), "3".into()),
        ("browse_max_nodes".into(), "17".into()),
    ]
    .into();
    let browse = SetupBrowse::from_settings(&settings).unwrap();
    let roundtrip: SetupBrowse = toml::from_str(&toml::to_string(&browse).unwrap()).unwrap();
    let device = roundtrip
        .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
        .build()
        .unwrap();
    assert_eq!(device.browse.root.to_string(), "i=84");
    assert_eq!(device.browse.max_depth.get(), 3);
    assert_eq!(device.browse.max_nodes.get(), 17);
}

#[test]
fn invalid_or_unknown_options_fail_without_echoing_values() {
    for (key, value) in [
        ("browse_max_depth", "0"),
        ("browse_max_nodes", "4294967296"),
        ("browse_root", "private-marker-invalid-address"),
        ("password", "private-marker"),
    ] {
        let error = SetupBrowse::from_settings(&[(key.into(), value.into())].into()).unwrap_err();
        assert!(!error.contains("private-marker"));
    }
}

#[test]
fn per_source_settings_declare_optional_inheritance_and_explicit_native_limits() {
    use kyubi_connectors::opcua::SourceReadSettings;
    let inherited = SourceReadSettings {
        sampling_interval_ms: None,
        queue_size: None,
    };
    assert_eq!(
        SourceReadSettings::from_settings(&inherited.values()).unwrap(),
        inherited
    );
    let explicit = SourceReadSettings {
        sampling_interval_ms: Some(0),
        queue_size: Some(7),
    };
    assert_eq!(
        SourceReadSettings::from_settings(&explicit.values()).unwrap(),
        explicit
    );
    let changes = inherited.describe_changes(explicit).unwrap();
    assert!(changes.contains("inherit publishing interval"));
    assert!(changes.contains("automatic"));
    assert!(changes.contains("values/channel"));
    assert!(explicit.describe_changes(explicit).unwrap().is_empty());
    for (name, invalid) in [
        ("queue_size", "0"),
        ("queue_size", "4294967296"),
        ("sampling_interval_ms", "9223372036854775808"),
        ("sampling_interval_ms", "-1"),
        ("endpoint", "opc.tcp://elsewhere:4840"),
    ] {
        let mut values = explicit.values();
        values.insert(name.into(), invalid.into());
        assert!(
            SourceReadSettings::from_settings(&values).is_err(),
            "reject {name}"
        );
    }
}
