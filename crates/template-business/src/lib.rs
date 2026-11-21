//! Copy with its connectors folder. Only this package knows source field names.
use kyubi_adapter_contract::submission::IdentityPart;
use kyubi_adapter_contract::{adapter::*, connection_setup::SetupAdapter};
use kyubi_ingest_json::{
    business_reader::Limits,
    plugin::read::PageBinding,
    plugin::{Operation, ProtocolError},
    snapshot::{JsonSnapshot, SnapshotSettings},
};
use serde_json::{Value, json};
use std::path::Path;
/// Package-owned example mapping, never a host default.
pub const MAPPING: &[u8] = include_bytes!("../../../connectors/template-business/mapping.json");
/// Capture the reviewed mapping document, preserving its exact bytes in the binding.
pub fn mapping() -> Result<String, String> {
    kyubi_process::data::text(
        "mapping.json",
        std::str::from_utf8(MAPPING).map_err(|_| "Invalid bundled mapping")?,
    )
}
/// Package-owned example settings, including the declared entity kind.
pub const SETTINGS: &str = include_str!("../../../connectors/template-business/settings.json");
/// Explicit source and runtime budgets.
pub fn policy() -> Result<Limits, String> {
    kyubi_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/template-business/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// The installed package advertises the existing business-v1 capability.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter = kyubi_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/template-business/setup.toml"),
    )
    .map_err(|e| e.to_string())?;
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        "business-v1",
        ResourceKind::Business,
    )
    .map_err(|error| error.to_string())?;
    let presentation: kyubi_business::business_presentation::Declaration =
        kyubi_process::data::toml(
            "presentation.toml",
            include_str!("../../../connectors/template-business/presentation.toml"),
        )?;
    manifest
        .set_section(&presentation)
        .map_err(|error| error.to_string())?;
    manifest.capabilities = vec![ReadCapability::BusinessPages];
    manifest.protocols = vec!["template-records".into()];
    Ok(manifest)
}
/// Exact profile hash covers selectors, source binding and mapping bytes.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let part = |key: &str| {
        IdentityPart::new(settings[key].as_str().ok_or("Missing binding")?)
            .map_err(|e| e.to_string())
    };
    let digest = serde_json::to_vec(&json!({"settings":settings,"mapping":mapping()?}))
        .map_err(|e| e.to_string())?;
    Ok(PageBinding {
        scope: part("scope")?,
        instance: part("instance")?,
        entity_kind: part("entity_kind")?,
        config_digest: kyubi_adapter_contract::submission::payload_digest(&digest)
            .map_err(|e| e.to_string())?,
    })
}
/// Package-specific plan/selector interpretation on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = || ProtocolError::Document;
    match operation {
        Operation::Describe => Ok(
            json!({"plugin_id":"template-business","plugin_version":env!("CARGO_PKG_VERSION"),"capabilities":["plan_read","decode_page"]}),
        ),
        Operation::PlanRead => Ok(json!({"path":["records"],"query":[]})),
        Operation::DecodePage => {
            let settings = &params["settings"];
            let policy = policy().map_err(|_| invalid())?;
            let binding = binding(settings).map_err(|_| invalid())?;
            let selector = SnapshotSettings {
                records: settings["records"].as_str().ok_or_else(invalid)?.into(),
                identity: settings["identity"].as_str().ok_or_else(invalid)?.into(),
            };
            let decoder =
                JsonSnapshot::new(selector, binding, policy.page, policy.mapping.path_depth)
                    .map_err(|_| invalid())?;
            let page = decoder
                .decode(params["body"].as_str().ok_or_else(invalid)?.as_bytes())
                .map_err(|_| invalid())?;
            let submissions = page
                .submissions
                .iter()
                .map(|entry| {
                    let bytes = entry.encode().map_err(|_| invalid())?;
                    serde_json::from_slice::<Value>(&bytes).map_err(|_| invalid())
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"submissions":submissions,"next_token":page.next_token}))
        }
    }
}
/// Loopback-only disposable record server. Editing the supplied file changes the
/// next GET response; requests never write to the record system.
pub async fn simulate(address: &str, record: &Path) -> Result<(), String> {
    use tokio::net::TcpListener;
    let address: std::net::SocketAddr = address.parse().map_err(|_| "Invalid simulator address")?;
    if !address.ip().is_loopback() {
        return Err("Simulator requires loopback".into());
    }
    let listener = TcpListener::bind(address)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "READY http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    serve(listener, record).await
}
/// Existing-listener variant for race-free disposable tests.
pub async fn serve(listener: tokio::net::TcpListener, record: &Path) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let limits = policy()?;
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let exchange = async {
            let mut header = Vec::new();
            loop {
                if header.len() >= limits.http.response_header_bytes.get() {
                    return Err("Simulator request budget".to_owned());
                }
                header.push(stream.read_u8().await.map_err(|e| e.to_string())?);
                if header.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let (status, body) = if header.starts_with(b"GET /records HTTP/1.1\r\n") {
                let file = std::fs::File::open(record).map_err(|e| e.to_string())?;
                let mut body = Vec::new();
                std::io::Read::take(file, limits.http.response_bytes.get() as u64 + 1)
                    .read_to_end(&mut body)
                    .map_err(|e| e.to_string())?;
                if body.len() > limits.http.response_bytes.get() {
                    return Err("Simulator response budget".into());
                }
                ("200 OK", body)
            } else {
                ("405 Method Not Allowed", Vec::new())
            };
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .map_err(|e| e.to_string())?;
            stream.write_all(&body).await.map_err(|e| e.to_string())
        };
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(limits.http.timeout_ms.get()),
            exchange,
        )
        .await;
    }
}
use std::io::Read;
