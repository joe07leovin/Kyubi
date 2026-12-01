//! Native SDK compatibility, strict policy and independently observed Hello.
#![allow(clippy::unwrap_used)]
use kyubi_connectors::opcua::{OpcUaDevice, ReadOnlySession, SdkLimits, SetupOptions, SetupTuning};
use kyubi_core::EdgeId;
use std::{collections::BTreeMap, time::Duration};

fn nondefault() -> SdkLimits {
    SdkLimits {
        max_array_length: 777,
        max_string_length: 32768,
        max_byte_string_length: 49152,
        max_chunk_count: 8,
        max_chunk_size: 16384,
        max_incoming_chunk_size: 24576,
        max_message_size: 131072,
        channel_lifetime_ms: 120000,
        session_lease_ms: 45000,
        request_timeout_ms: 9000,
        publish_timeout_ms: 11000,
        min_publish_interval_ms: 37,
        ..Default::default()
    }
}
#[test]
fn old_tuning_stays_absent_and_explicit_policy_is_complete_versioned_and_strict() {
    let old: SetupTuning = toml::from_str("publishing_interval_ms=250\n").unwrap();
    assert!(old.sdk.is_none());
    assert_eq!(
        toml::to_string(&old).unwrap(),
        "publishing_interval_ms = 250\n"
    );
    let device = OpcUaDevice::builder("old-sdk", "opc.tcp://127.0.0.1:9")
        .build()
        .unwrap();
    assert_eq!(device.sdk_policy(), SdkLimits::legacy_019());
    let requested = SdkLimits {
        max_message_size: 131072,
        ..Default::default()
    };
    let device = OpcUaDevice::builder("explicit-sdk", "opc.tcp://127.0.0.1:9")
        .sdk_limits(requested)
        .build()
        .unwrap();
    assert_eq!(device.sdk, Some(requested));
    let bytes = toml::to_string(&requested).unwrap();
    assert_eq!(toml::from_str::<SdkLimits>(&bytes).unwrap(), requested);
    assert!(toml::from_str::<SdkLimits>(&bytes.replace("version = 1\n", "")).is_err());
    assert!(toml::from_str::<SdkLimits>(&bytes.replace("max_array_length = 1000\n", "")).is_err());
    assert!(toml::from_str::<SdkLimits>(&format!("{bytes}unknown=1\n")).is_err());
    let mut bad = requested;
    bad.version = 2;
    assert!(bad.validate().is_err());
    bad = requested;
    bad.max_chunk_count = 0;
    assert!(bad.validate().is_err());
    bad = requested;
    bad.max_chunk_size = 8191;
    assert!(bad.validate().is_err());
    bad = requested;
    bad.request_timeout_ms = 0;
    assert!(bad.validate().is_err());
    let document: toml::Table =
        toml::from_str("id='old-sdk'\nendpoint='opc.tcp://127.0.0.1:9'\n").unwrap();
    let values = SetupOptions::values_from_document(&document).unwrap();
    for (key, value) in SdkLimits::legacy_019().values().unwrap() {
        assert_eq!(values[&key], value);
    }
}
#[test]
fn declared_file_values_and_the_same_native_group_validator_roundtrip() {
    let declaration: toml::Value =
        toml::from_str(kyubi_connectors::opcua::SETUP_DECLARATION).unwrap();
    let mut values: BTreeMap<String, String> = declaration["adapter"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| Some((f["id"].as_str()?.into(), f.get("default")?.as_str()?.into())))
        .collect();
    values.extend(nondefault().values().unwrap());
    let options = SetupOptions::from_settings(&values).unwrap();
    assert_eq!(options.tuning.sdk, Some(nondefault()));
    let device = options
        .apply(OpcUaDevice::builder("sdk-form", "opc.tcp://127.0.0.1:9"))
        .build()
        .unwrap();
    assert_eq!(device.sdk_policy(), nondefault());
    let tuning = toml::to_string(&options.tuning).unwrap();
    assert_eq!(
        toml::from_str::<SetupTuning>(&tuning).unwrap().sdk,
        Some(nondefault())
    );
    let before = values.clone();
    values.remove("sdk_max_array_length");
    assert!(SetupOptions::from_settings(&values).is_err());
    values = before;
    values.insert("sdk_version".into(), "1".into());
    assert!(SetupOptions::from_settings(&values).is_err());
}
#[tokio::test]
async fn configured_hello_limits_reach_the_real_endpoint_discovery_socket() {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (sent, received) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut header = [0u8; 8];
        stream.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..4], b"HELF");
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        assert!((32..512).contains(&size), "bounded controlled fixture");
        let mut message = header.to_vec();
        message.resize(size, 0);
        stream.read_exact(&mut message[8..]).await.unwrap();
        sent.send(message).unwrap();
        let mut sink = [0];
        let _ = stream.read(&mut sink).await;
    });
    let policy = nondefault();
    let device = OpcUaDevice::builder("sdk-wire", format!("opc.tcp://{address}"))
        .sdk_limits(policy)
        .timeouts(
            Duration::from_millis(500),
            Duration::from_secs(2),
            Duration::from_secs(1),
        )
        .build()
        .unwrap();
    let client = tokio::spawn(async move {
        ReadOnlySession::connect(&device, &EdgeId::new("sdk-wire-test").unwrap()).await
    });
    let message = tokio::time::timeout(Duration::from_secs(3), received)
        .await
        .unwrap()
        .unwrap();
    let word = |offset| u32::from_le_bytes(message[offset..offset + 4].try_into().unwrap());
    assert_eq!(word(12), policy.max_incoming_chunk_size as u32);
    assert_eq!(word(16), policy.max_chunk_size as u32);
    assert_eq!(word(20), policy.max_message_size as u32);
    assert_eq!(word(24), policy.max_chunk_count as u32);
    assert!(
        client.await.unwrap().is_err(),
        "fixture deliberately supplies no ACK"
    );
    server.await.unwrap();
}

#[test]
fn shared_native_sdk_keeps_the_existing_read_descriptor_bytes() {
    let declaration = kyubi_connectors::opcua::SETUP_DECLARATION;
    // Device identity is the intentional new package metadata. Every pre-existing
    // descriptor byte remains covered by the frozen pre-sharing answer.
    let identity = "device_identity = [{ field = \"endpoint\", kind = \"network_host\" }]\n";
    assert_eq!(declaration.matches(identity).count(), 1);
    assert_eq!(
        declaration.replacen(identity, "", 1).as_bytes(),
        include_bytes!("../fixtures/setup-pre-sdk-sharing.toml")
    );
}
