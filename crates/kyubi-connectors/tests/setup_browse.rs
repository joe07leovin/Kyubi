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
