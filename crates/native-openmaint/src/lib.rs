//! openMAINT / CMDBuild REST v3 read-only business package. Only this package
//! knows CMDBuild routes, fields and cursors; transport, outbox and WAL
//! delivery are the shared business services.
pub mod canonical;
pub mod cmdbuild;
pub mod simulator;

use kyubi_core::{adapter::*, business::IdentityPart, connection_setup::SetupAdapter};
use kyubi_ingest_json::{
    business_reader::Limits,
    plugin::read::{DecodedPage, PageBinding},
    plugin::{Operation, ProtocolError},
};
use serde_json::{Value, json};

/// Package-owned mapping for the simulator's placeholder class.
pub const MAPPING: &[u8] = include_bytes!("../../../connectors/native-openmaint/mapping.json");
/// Package-owned example settings.
pub const SETTINGS: &str = include_str!("../../../connectors/native-openmaint/settings.json");
/// Explicit source and runtime budgets.
pub fn policy() -> Result<Limits, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-openmaint/policy.toml"
    ))
    .map_err(|e| e.to_string())
}
/// The installed package advertises the existing business-v1 capability.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter = toml::from_str(include_str!(
        "../../../connectors/native-openmaint/setup.toml"
    ))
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
    )?;
    manifest.capabilities = vec![ReadCapability::BusinessPages];
    manifest.protocols = vec![cmdbuild::CONTRACT.into()];
    Ok(manifest)
}
/// Profile digest over the canonical settings (without the host's delivery
/// address) and the exact mapping bytes.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let profile = cmdbuild::Profile::load(settings)?;
    let mut source = settings.clone();
    if let Some(fields) = source.as_object_mut() {
        fields.remove("ingress");
    }
    let document = serde_json::to_string(&json!({
        "mapping": std::str::from_utf8(MAPPING).map_err(|_| "Invalid mapping")?,
        "settings": source,
    }))
    .map_err(|e| e.to_string())?;
    let raw: &serde_json::value::RawValue =
        serde_json::from_str(&document).map_err(|_| "Invalid settings")?;
    let canonical = canonical::encode(raw).map_err(|_| "Invalid settings")?;
    let part = |value: String| IdentityPart::new(value).map_err(|e| e.to_string());
    Ok(PageBinding {
        scope: part(profile.scope.clone())?,
        instance: part(profile.instance.clone())?,
        entity_kind: part(profile.entity_kind())?,
        config_digest: kyubi_core::business::payload_digest(canonical.as_bytes())
            .map_err(|e| e.to_string())?,
    })
}
/// Decode one CMDBuild page into validated business submissions.
pub fn decode(settings: &Value, cursor: Option<&str>, body: &str) -> Result<DecodedPage, String> {
    let profile = cmdbuild::Profile::load(settings)?;
    let binding = binding(settings)?;
    let limits = policy()?;
    let page = profile
        .decode_page(cursor, body)
        .map_err(|_| "openMAINT page refused: failed response, changed schema, wrong class, duplicate id, bad count or cursor")?;
    let mut submissions = Vec::with_capacity(page.entities.len());
    for (id, payload) in &page.entities {
        let payload = payload.as_bytes();
        let revision = kyubi_core::business::payload_digest(payload).map_err(|e| e.to_string())?;
        let content = kyubi_core::business::content_digest(
            kyubi_core::business::Operation::Upsert,
            kyubi_core::business::PayloadKind::Json,
            payload,
        )
        .map_err(|e| e.to_string())?;
        submissions.push(json!({
            "version":1,"scope":binding.scope.as_str(),"instance":binding.instance.as_str(),
            "entity_kind":binding.entity_kind.as_str(),"external_id":id,
            "revision":{"strategy":"content_sha256","value":revision.to_string()},
            "config_digest":binding.config_digest.to_string(),"source_updated_at_ms":null,
            "operation":"upsert","payload_kind":"json","payload_hex":hex(payload),
            "content_digest":content.to_string(),
        }));
    }
    DecodedPage::decode(
        json!({"submissions":submissions,"next_token":page.next_token}),
        &binding,
        limits.page,
    )
    .map_err(|e| e.to_string())
}
/// Package-specific plan/decode on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = |_| ProtocolError::Document;
    let cursor = match &params["cursor"] {
        Value::Null => None,
        Value::String(cursor) => Some(cursor.as_str()),
        _ => return Err(ProtocolError::Document),
    };
    match operation {
        Operation::Describe => Ok(json!({
            "plugin_id":"native-openmaint","plugin_version":env!("CARGO_PKG_VERSION"),
            "capabilities":["plan_read","decode_page"],
        })),
        Operation::PlanRead => cmdbuild::Profile::load(&params["settings"])
            .map_err(invalid)?
            .plan_read(cursor)
            .map_err(|_| ProtocolError::Document),
        Operation::DecodePage => {
            let body = params["body"].as_str().ok_or(ProtocolError::Document)?;
            let page = decode(&params["settings"], cursor, body).map_err(invalid)?;
            let submissions = page
                .submissions
                .iter()
                .map(|entry| {
                    let bytes = entry.encode().map_err(|_| ProtocolError::Document)?;
                    serde_json::from_slice::<Value>(&bytes).map_err(|_| ProtocolError::Document)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"submissions":submissions,"next_token":page.next_token}))
        }
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
