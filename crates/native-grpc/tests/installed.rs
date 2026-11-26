//! Installed package qualification against a local grpc service.
use anyhow::Result;
use kyubi_http_common::package::Source;
use std::path::Path;

#[tokio::test(flavor = "multi_thread")]
async fn installed_contract() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}/", listener.local_addr()?);
    let (_reporter, health) = tonic_health::server::health_reporter();
    let reflection = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(tonic_health::pb::FILE_DESCRIPTOR_SET)
        .build_v1()?;
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(health)
            .add_service(reflection)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    let examples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-grpc/example");
    let tmp = tempfile::tempdir()?;
    let profile = tmp.path().join("site.json");
    let mut site: serde_json::Value =
        serde_json::from_slice(&std::fs::read(examples.join("site.json"))?)?;
    let rpc = &mut site["transport"]["rpc"];
    rpc["schema"] = serde_json::Value::Null;
    rpc["service"] = "grpc.health.v1.Health".into();
    rpc["read"] = "Check".into();
    rpc["subscribe"] = "Watch".into();
    rpc["request"] = serde_json::json!({"service":""});
    site["transport"]["mode"] = "unary".into();
    site["route"] = "room".into();
    site["mapping"]["path"] = serde_json::json!(["{key}"]);
    site["mapping"]["fields"] = serde_json::json!({"value":["status"]});
    std::fs::write(&profile, serde_json::to_vec(&site)?)?;
    let case = toml::from_str(include_str!(
        "../../../connectors/native-grpc/example/qualification.toml"
    ))?;
    kyubi_source_conformance::conformance::qualify_endpoint(
        Path::new(env!("CARGO_BIN_EXE_native-grpc")),
        |p, h, b| native_grpc::source::Peer::documents().manifest(p, h, b),
        &case,
        [
            ("profile".into(), profile.to_string_lossy().into_owned()),
            ("endpoint".into(), endpoint),
        ]
        .into(),
        str::to_owned,
    )
    .await;
    Ok(())
}
