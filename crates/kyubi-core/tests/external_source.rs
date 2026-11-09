//! Additive external identities; known answers come from tools/kat/external-source-v1.cjs.
#![allow(clippy::unwrap_used)]
use kyubi_core::adapter_source::{external_address, installed_origin, split_external_address};
use kyubi_core::{ChannelAddress, DeviceId, Hash32, PayloadEncoding, Protocol, SourceChannel};

#[test]
fn external_address_boundaries_preserve_native_colons_and_utf8_exactly() {
    for native in ["axis:temp/é", "v1:9:vendor.ioanything", "0", "温度"] {
        let address = external_address("vendor.io", native).unwrap();
        assert_eq!(
            split_external_address(address.as_str()).unwrap(),
            ("vendor.io", native)
        );
    }
    for invalid in [
        "",
        "v2:1:ax",
        "v1:01:ax",
        "v1:0:ax",
        "v1:+1:ax",
        "v1:1:Arest",
        "v1:2:érest",
        "v1:99:a",
        "v1:1:a",
        "v1:999999999999999999999999:a",
    ] {
        assert!(split_external_address(invalid).is_err(), "{invalid}");
    }
    assert!(external_address("vendor:io", "axis").is_err());
    assert!(external_address("vendor.io", "").is_err());
}

#[test]
fn new_codes_and_ownership_match_independent_js_without_changing_old_codes() {
    let vectors = include_str!("fixtures/external-source-v1.txt");
    let get = |name| {
        vectors
            .lines()
            .find_map(|line| {
                line.split_once(' ')
                    .filter(|(key, _)| *key == name)
                    .map(|(_, value)| value)
            })
            .unwrap()
    };
    for (code, protocol) in [
        (1, Protocol::OpcUa),
        (2, Protocol::Modbus),
        (3, Protocol::Mqtt),
        (4, Protocol::External),
    ] {
        assert_eq!(protocol.code(), code);
        assert_eq!(Protocol::from_code(code), Some(protocol));
    }
    assert_eq!(Protocol::from_code(5), None);
    let mut channel = SourceChannel {
        device: DeviceId::new("device-1").unwrap(),
        protocol: Protocol::External,
        address: external_address("vendor.io", "axis:temp/é").unwrap(),
        encoding: PayloadEncoding::F64Be,
    };
    channel.validate().unwrap();
    assert_eq!(channel.id().to_string(), get("external_channel"));
    channel.encoding = PayloadEncoding::Bytes;
    assert_eq!(channel.id().to_string(), get("external_channel"));
    channel.address = ChannelAddress::new("invalid").unwrap();
    assert!(channel.validate().is_err());
    let package = Hash32::from_bytes([0x11; 32]);
    let config = Hash32::from_bytes([0x22; 32]);
    let endpoint = "bridge://site-a/machine-1";
    assert_eq!(
        installed_origin(Protocol::External, endpoint, package, config).to_string(),
        get("installed_origin")
    );
    assert_ne!(
        installed_origin(Protocol::OpcUa, endpoint, package, config),
        kyubi_core::source_lifecycle::source_origin(Protocol::OpcUa, endpoint)
    );
    assert_ne!(
        installed_origin(Protocol::External, endpoint, package, config),
        installed_origin(Protocol::External, endpoint, config, config)
    );
    assert_ne!(
        installed_origin(Protocol::External, endpoint, package, config),
        installed_origin(Protocol::External, endpoint, package, package)
    );
}

#[test]
fn external_readings_roundtrip_storage_and_malformed_envelopes_are_refused() {
    use kyubi_core::{Envelope, MonoNs, RawReading, Record, RunId, SeqId, TimestampMs};
    let mut reading = RawReading {
        channel: SourceChannel {
            device: DeviceId::new("device-1").unwrap(),
            protocol: Protocol::External,
            address: external_address("vendor.io", "axis:temp/é").unwrap(),
            encoding: PayloadEncoding::Bytes,
        },
        payload: vec![0, 255].into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(0),
        t_mono: MonoNs::new(0),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    };
    let envelope = Envelope::seal(
        SeqId::new(1).unwrap(),
        Hash32::from_bytes([0; 32]),
        Record::RawPayload(reading.clone()),
    );
    assert_eq!(Envelope::decode(&envelope.to_bytes()).unwrap(), envelope);
    reading.channel.address = ChannelAddress::new("not-canonical").unwrap();
    let invalid = Envelope::seal(
        SeqId::new(1).unwrap(),
        Hash32::from_bytes([0; 32]),
        Record::RawPayload(reading),
    );
    assert!(Envelope::decode(&invalid.to_bytes()).is_err());
}

#[test]
fn source_frames_reject_write_operations_duplicates_and_ambiguous_metadata() {
    use kyubi_core::adapter_source::{SourceReply, SourceRequest, WireChannel, WireProtocol};
    for text in [
        r#"{"version":1,"request_id":1,"operation":{"kind":"write"}}"#,
        r#"{"version":1,"version":1,"request_id":1,"operation":{"kind":"describe"}}"#,
        r#"{"version":1,"request_id":1,"operation":{"kind":"describe","extra":true}}"#,
    ] {
        assert!(serde_json::from_str::<SourceRequest>(text).is_err());
    }
    assert!(serde_json::from_str::<SourceReply>(r#"{"version":1,"request_id":1,"result":{"kind":"read","samples":[{"channel":{"protocol":{"namespace":"fixture","code":4},"address":"a","encoding":"u8"},"payload":[256]}]}}"#).is_err());
    let device = DeviceId::new("device-1").unwrap();
    let wire = WireChannel {
        protocol: WireProtocol {
            namespace: "fixture".into(),
            code: 1,
        },
        address: "same-native-address".into(),
        encoding: "u8".into(),
    };
    let native = SourceChannel {
        device: device.clone(),
        protocol: Protocol::OpcUa,
        address: ChannelAddress::new("same-native-address").unwrap(),
        encoding: PayloadEncoding::U8,
    };
    assert_eq!(wire.source_channel(&device).unwrap().id(), native.id());
}
