#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Open adapter identities; known answers come from tools/kat/external-source-v1.cjs.
use kyubi_adapter_contract::adapter_source::installed_origin;
use kyubi_core::{ChannelAddress, DeviceId, Hash32, PayloadEncoding, SourceChannel};

fn vector(key: &str) -> &str {
    include_str!("../fixtures/external-source-v1.txt")
        .lines()
        .find_map(|line| {
            line.split_once(' ')
                .filter(|(name, _)| *name == key)
                .map(|(_, value)| value)
        })
        .unwrap()
}

#[test]
fn adapter_addresses_are_exact_and_namespaced_by_adapter() {
    for native in ["axis:temp/é", "v1:9:vendor.ioanything", "0", "温度"] {
        let wire = kyubi_adapter_contract::adapter_source::WireChannel {
            settings: Default::default(),
            protocol: kyubi_adapter_contract::adapter_source::WireProtocol {
                namespace: "vendor.io".into(),
            },
            address: native.into(),
            encoding: "bytes".into(),
        };
        let mut channel = wire
            .source_channel(&DeviceId::new("device-1").unwrap())
            .unwrap();
        assert_eq!(channel.address.as_str(), native);
        assert_eq!(channel.adapter, "vendor.io");
        if native == "axis:temp/é" {
            assert_eq!(channel.id().to_string(), vector("external_channel"));
        }
        let before = channel.id();
        channel.adapter = "vendor.other".into();
        assert_ne!(channel.id(), before);
        channel.adapter.clear();
        assert!(channel.validate().is_err());
    }
}
#[test]
fn adapter_owned_origins_separate_package_and_configuration() {
    let package = Hash32::from_bytes([0x11; 32]);
    let config = Hash32::from_bytes([0x22; 32]);
    let endpoint = "bridge://site-a/machine-1";
    let origin = installed_origin("vendor.io", endpoint, package, config);
    assert_eq!(origin.to_string(), vector("installed_origin"));
    assert_ne!(
        origin,
        installed_origin("vendor.other", endpoint, package, config)
    );
    assert_ne!(
        origin,
        installed_origin("vendor.io", endpoint, config, config)
    );
    assert_ne!(
        origin,
        installed_origin("vendor.io", endpoint, package, package)
    );
}
#[test]
fn arbitrary_adapter_readings_roundtrip_sealed_storage() {
    use kyubi_core::{Envelope, MonoNs, RawReading, Record, RunId, SeqId, TimestampMs};
    let reading = RawReading {
        channel: SourceChannel {
            device: DeviceId::new("device-1").unwrap(),
            adapter: "vendor.io".into(),
            address: ChannelAddress::new("axis:temp/é").unwrap(),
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
    let sealed = Envelope::seal(
        SeqId::new(1).unwrap(),
        Hash32::from_bytes([0; 32]),
        Record::RawPayload(reading),
    );
    assert_eq!(Envelope::decode(&sealed.to_bytes()).unwrap(), sealed);
}

#[test]
fn source_frames_reject_write_operations_duplicates_and_ambiguous_metadata() {
    use kyubi_adapter_contract::adapter_source::{
        SourceReply, SourceRequest, WireChannel, WireProtocol,
    };
    for text in [
        r#"{"version":1,"request_id":1,"operation":{"kind":"write"}}"#,
        r#"{"version":1,"version":1,"request_id":1,"operation":{"kind":"describe"}}"#,
        r#"{"version":1,"request_id":1,"operation":{"kind":"describe","extra":true}}"#,
    ] {
        assert!(serde_json::from_str::<SourceRequest>(text).is_err());
    }
    assert!(serde_json::from_str::<SourceReply>(r#"{"version":1,"request_id":1,"result":{"kind":"read","samples":[{"channel":{"protocol":{"namespace":"fixture"},"address":"a","encoding":"u8"},"payload":[256]}]}}"#).is_err());
    let device = DeviceId::new("device-1").unwrap();
    let wire = WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: "fixture".into(),
        },
        address: "same-native-address".into(),
        encoding: "u8".into(),
    };
    let native = SourceChannel {
        device: device.clone(),
        adapter: "fixture".into(),
        address: ChannelAddress::new("same-native-address").unwrap(),
        encoding: PayloadEncoding::U8,
    };
    assert_eq!(wire.source_channel(&device).unwrap().id(), native.id());
}
