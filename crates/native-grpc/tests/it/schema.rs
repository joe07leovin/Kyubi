//! Profile and transport regression checks.
use anyhow::Result;
use native_grpc::{load_schema, method};
use prost::Message;
use prost_reflect::DynamicMessage;
use serde_json::json;
use std::path::Path;

#[test]
fn discover_then_roundtrip_and_reject_truncated_protobuf() -> Result<()> {
    let profile_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-grpc/example");
    let pool = load_schema(
        &profile_dir.join("telemetry.proto"),
        std::slice::from_ref(&profile_dir),
    )?;
    let rpc = method(&pool, "example.Signals", "Watch")?;
    assert!(rpc.is_server_streaming());
    assert!(method(&pool, "example.Signals", "Missing").is_err());
    let desc = rpc.output();
    assert!(DynamicMessage::decode(desc.clone(), &[0x0a, 0xff][..]).is_err());
    let limits =
        serde_json::from_slice(include_bytes!("../../../../config/translation/limits.json"))?;
    let language = kyubi_clr::profile::Profile::load(
        include_bytes!("../../../../connectors/native-grpc/example/mapping.json"),
        limits,
    )?;
    for n in 0..10000 {
        let msg = DynamicMessage::deserialize(desc.clone(), json!({"key":"room","value":n}))?;
        let bytes = msg.encode_to_vec();
        let decoded = DynamicMessage::decode(desc.clone(), bytes.as_slice())?;
        let rows = native_grpc::mapping::decode(&decoded, "readings", &language)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "room");
        assert_eq!(rows[0].value.get().parse::<f64>()?, f64::from(n));
    }
    Ok(())
}
