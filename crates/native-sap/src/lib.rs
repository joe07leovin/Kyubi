//! Read-only SAP OData V2 business package (equipment, maintenance orders and
//! their cost items). Built from public documentation only and not proven on a
//! real system; every request and field is cited in connectors/native-sap.
//! Only this package knows SAP service, entity set and field names.
use kyubi_core::{adapter::*, business::IdentityPart, connection_setup::SetupAdapter};
use kyubi_ingest_json::{
    business_reader::Limits,
    plugin::read::PageBinding,
    plugin::{Operation, ProtocolError},
    snapshot::{JsonSnapshot, SnapshotSettings},
};
use reqwest::Url;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Package-owned mappings, one per declared entity kind, never host defaults.
pub const MAPPINGS: &[(&str, &[u8])] = &[
    (
        "equipment",
        include_bytes!("../../../connectors/native-sap/mapping-equipment.json"),
    ),
    (
        "maintenance-order",
        include_bytes!("../../../connectors/native-sap/mapping-orders.json"),
    ),
    (
        "maintenance-order-cost-item",
        include_bytes!("../../../connectors/native-sap/mapping-costs.json"),
    ),
];
/// Example equipment settings (API_EQUIPMENT, entity set Equipment).
pub const SETTINGS_EQUIPMENT: &str =
    include_str!("../../../connectors/native-sap/settings-equipment.json");
/// Example order settings (API_MAINTENANCEORDER, entity set MaintenanceOrder).
pub const SETTINGS_ORDERS: &str =
    include_str!("../../../connectors/native-sap/settings-orders.json");
/// Example cost item settings (API_MAINTENANCEORDER, MaintOrderActlPlndCostItm/Set).
pub const SETTINGS_COSTS: &str = include_str!("../../../connectors/native-sap/settings-costs.json");
/// OData V2 metadata member present in every entity; kept raw, never requested.
const METADATA: &str = "__metadata";
/// Entities per simulator page when a simulator file holds an array.
pub const SIMULATOR_PAGE: usize = 2;

/// Explicit source and runtime budgets.
pub fn policy() -> Result<Limits, String> {
    toml::from_str(include_str!("../../../connectors/native-sap/policy.toml"))
        .map_err(|e| e.to_string())
}
/// The installed package advertises the existing business-v1 capability.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter =
        toml::from_str(include_str!("../../../connectors/native-sap/setup.toml"))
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
    // The only shape implemented: OData V2 JSON (d/results, d/__next).
    manifest.protocols = vec!["sap-odata-v2-json".into()];
    Ok(manifest)
}
/// Mapping table for the settings' declared entity kind.
pub fn mapping_for(settings: &Value) -> Result<&'static [u8], String> {
    let kind = settings["entity_kind"]
        .as_str()
        .ok_or("Missing entity kind")?;
    MAPPINGS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, bytes)| *bytes)
        .ok_or_else(|| "Undeclared entity kind".into())
}
/// Exact profile hash covers selectors, endpoint, source binding and mapping bytes.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let part = |key: &str| {
        IdentityPart::new(settings[key].as_str().ok_or("Missing binding")?)
            .map_err(|e| e.to_string())
    };
    let mapping = std::str::from_utf8(mapping_for(settings)?).map_err(|_| "Invalid mapping")?;
    let digest = serde_json::to_vec(&json!({"settings":settings,"mapping":mapping}))
        .map_err(|e| e.to_string())?;
    Ok(PageBinding {
        scope: part("scope")?,
        instance: part("instance")?,
        entity_kind: part("entity_kind")?,
        config_digest: kyubi_core::business::payload_digest(&digest).map_err(|e| e.to_string())?,
    })
}
/// Comma-separated `$select` list: exactly the top-level fields the mapping
/// documents, so undocumented fields are not requested.
pub fn select_list(mapping: &[u8]) -> Result<String, String> {
    let value: Value = serde_json::from_slice(mapping).map_err(|_| "Invalid mapping")?;
    let mut names: Vec<String> = Vec::new();
    for rule in value["fields"].as_array().ok_or("Invalid mapping")? {
        let from = rule["from"].as_str().ok_or("Invalid mapping")?;
        let name = from
            .strip_prefix('/')
            .and_then(|rest| rest.split('/').next())
            .ok_or("Invalid mapping")?;
        if name != METADATA && !names.iter().any(|known| known == name) {
            names.push(name.into());
        }
    }
    if names.is_empty() {
        return Err("Empty select list".into());
    }
    Ok(names.join(","))
}
fn checked_segment(value: &str) -> Result<&str, String> {
    if value.is_empty()
        || matches!(value, "." | "..")
        || value.contains(['/', '\\', '%', '?', '#', ':'])
        || value.chars().any(char::is_control)
    {
        return Err("Invalid path segment".into());
    }
    Ok(value)
}
/// Path segments below the endpoint: service path, entity set (with key
/// parameters for a parameterised entity) and optional navigation property.
pub fn segments(settings: &Value) -> Result<Vec<String>, String> {
    let mut path = Vec::new();
    for part in settings["service"]
        .as_array()
        .ok_or("Missing service path")?
    {
        path.push(checked_segment(part.as_str().ok_or("Invalid service path")?)?.to_owned());
    }
    if path.is_empty() {
        return Err("Missing service path".into());
    }
    let set = checked_segment(
        settings["entity_set"]
            .as_str()
            .ok_or("Missing entity set")?,
    )?;
    let mut resource = set.to_owned();
    if let Some(parameters) = settings.get("parameters") {
        let parameters = parameters.as_object().ok_or("Invalid parameters")?;
        if parameters.is_empty() {
            return Err("Invalid parameters".into());
        }
        let mut keys = Vec::new();
        for (name, value) in parameters {
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err("Invalid parameter name".into());
            }
            // Edm.String key literal: quoted, single quotes doubled.
            let value = checked_segment(value.as_str().ok_or("Invalid parameter value")?)?;
            keys.push(format!("{name}='{}'", value.replace('\'', "''")));
        }
        resource = format!("{set}({})", keys.join(","));
    }
    path.push(resource);
    if let Some(navigation) = settings.get("navigation") {
        path.push(checked_segment(navigation.as_str().ok_or("Invalid navigation")?)?.to_owned());
    }
    Ok(path)
}
/// Absolute URL of the first request, built as the shared transport builds it.
fn request_url(endpoint: &str, settings: &Value) -> Result<Url, String> {
    let mut url = Url::parse(endpoint).map_err(|_| "Invalid endpoint")?;
    for part in segments(settings)? {
        url.path_segments_mut()
            .map_err(|_| "Invalid endpoint")?
            .pop_if_empty()
            .push(&part);
    }
    Ok(url)
}
/// Read plan: first page selects mapped fields; a continuation repeats exactly
/// the query of the server's `__next` link on the same path.
pub fn plan(settings: &Value, cursor: Option<&str>) -> Result<Value, String> {
    let path = segments(settings)?;
    let query: Vec<Value> = match cursor {
        None => {
            let mut query =
                vec![json!({"name":"$select","value":select_list(mapping_for(settings)?)?})];
            if let Some(client) = settings.get("sap_client") {
                query.push(
                    json!({"name":"sap-client","value":client.as_str().ok_or("Invalid client")?}),
                );
            }
            query
        }
        Some(token) => Url::parse(&format!("http://cursor.invalid/?{token}"))
            .map_err(|_| "Invalid continuation")?
            .query_pairs()
            .map(|(name, value)| json!({"name":name,"value":value}))
            .collect(),
    };
    if query.is_empty() {
        return Err("Empty continuation".into());
    }
    Ok(json!({"path":path,"query":query}))
}
/// Server-driven paging: `d.__next` names the next partial set. It is followed
/// only on the configured origin and the same resource path; the continuation
/// token is its exact query. Anything else refuses the page visibly.
pub fn next_token(settings: &Value, body: &[u8]) -> Result<Option<String>, String> {
    let value: Value = serde_json::from_slice(body).map_err(|_| "Invalid page")?;
    let Some(next) = value.pointer("/d/__next") else {
        return Ok(None);
    };
    let next = next.as_str().ok_or("Invalid next link")?;
    let endpoint = settings["endpoint"]
        .as_str()
        .ok_or("Next link without a configured endpoint")?;
    let request = request_url(endpoint, settings)?;
    let target = request.join(next).map_err(|_| "Invalid next link")?;
    if target.origin() != request.origin()
        || target.path() != request.path()
        || !target.username().is_empty()
        || target.password().is_some()
        || target.fragment().is_some()
    {
        return Err("Next link leaves the configured resource".into());
    }
    match target.query() {
        Some(query) if !query.is_empty() => Ok(Some(query.to_owned())),
        _ => Err("Next link has no continuation".into()),
    }
}
/// Package-specific plan/selector interpretation on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = || ProtocolError::Document;
    match operation {
        Operation::Describe => Ok(
            json!({"plugin_id":"native-sap","plugin_version":env!("CARGO_PKG_VERSION"),"capabilities":["plan_read","decode_page"]}),
        ),
        Operation::PlanRead => {
            plan(&params["settings"], params["cursor"].as_str()).map_err(|_| invalid())
        }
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
            let body = params["body"].as_str().ok_or_else(invalid)?.as_bytes();
            let page = decoder.decode(body).map_err(|_| invalid())?;
            let next = next_token(settings, body).map_err(|_| invalid())?;
            let submissions = page
                .submissions
                .iter()
                .map(|entry| {
                    let bytes = entry.encode().map_err(|_| invalid())?;
                    serde_json::from_slice::<Value>(&bytes).map_err(|_| invalid())
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"submissions":submissions,"next_token":next}))
        }
    }
}
/// `Authorization` value for HTTP Basic (RFC 7617): base64 of `user:password`.
/// Kept in this package; a shared helper is a candidate for consolidation.
pub fn basic_authorization(user: &str, password: &str) -> Result<String, String> {
    if user.contains(':') || user.chars().chain(password.chars()).any(char::is_control) {
        return Err("Invalid Basic credential".into());
    }
    Ok(format!(
        "Basic {}",
        base64(format!("{user}:{password}").as_bytes())
    ))
}
/// `Authorization` value for a bearer token (RFC 6750).
pub fn bearer_authorization(token: &str) -> Result<String, String> {
    if token.is_empty() || token.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Invalid bearer credential".into());
    }
    Ok(format!("Bearer {token}"))
}
fn base64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Files the simulator serves: equipment, orders and cost items. A missing file
/// answers 404 for that entity set.
#[derive(Clone, Default)]
pub struct SimulatorFiles {
    /// API_EQUIPMENT/Equipment.
    pub equipment: Option<PathBuf>,
    /// API_MAINTENANCEORDER/MaintenanceOrder.
    pub orders: Option<PathBuf>,
    /// API_MAINTENANCEORDER/MaintOrderActlPlndCostItm(P_GLAccountHierarchy='...')/Set.
    pub costs: Option<PathBuf>,
}
/// Loopback-only disposable OData V2 simulator. Editing a file changes the next
/// GET response; requests never write to the record system.
pub async fn simulate(address: &str, files: SimulatorFiles) -> Result<(), String> {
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
    serve(listener, files).await
}
fn simulator_file<'a>(path: &str, files: &'a SimulatorFiles) -> Option<&'a Path> {
    let file = match path {
        "/sap/opu/odata/sap/API_EQUIPMENT/Equipment" => &files.equipment,
        "/sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder" => &files.orders,
        _ if path
            .strip_prefix(
                "/sap/opu/odata/sap/API_MAINTENANCEORDER/MaintOrderActlPlndCostItm(P_GLAccountHierarchy='",
            )
            .is_some_and(|rest| rest.len() > "')/Set".len() && rest.ends_with("')/Set")) =>
        {
            &files.costs
        }
        _ => return None,
    };
    file.as_deref()
}
/// One OData V2 JSON page from a simulator file: an object is one entity, an
/// array is paged by `$skiptoken` with an absolute `__next` link.
fn simulator_page(record: &[u8], origin: &str, path: &str, query: &str) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(record).map_err(|_| "Simulator file is not UTF-8")?;
    let text = text.trim();
    let start: usize = Url::parse(&format!("http://simulator.invalid/?{query}"))
        .map_err(|_| "Invalid query")?
        .query_pairs()
        .find(|(name, _)| name == "$skiptoken")
        .map(|(_, value)| value.parse().map_err(|_| "Invalid skiptoken"))
        .transpose()?
        .unwrap_or(0);
    let (entities, total): (Vec<&str>, usize) = if text.starts_with('[') {
        let all: Vec<&serde_json::value::RawValue> =
            serde_json::from_str(text).map_err(|_| "Simulator file is not JSON")?;
        let total = all.len();
        (
            all.iter()
                .skip(start)
                .take(SIMULATOR_PAGE)
                .map(|raw| raw.get())
                .collect(),
            total,
        )
    } else {
        // Exact bytes of the file, so the record the reader keeps is the file.
        serde_json::from_str::<&serde_json::value::RawValue>(text)
            .map_err(|_| "Simulator file is not JSON")?;
        (if start == 0 { vec![text] } else { vec![] }, 1)
    };
    let mut body = format!("{{\"d\":{{\"results\":[{}]", entities.join(","));
    let next = start + SIMULATOR_PAGE;
    if text.starts_with('[') && next < total {
        body.push_str(&format!(
            ",\"__next\":{}",
            json!(format!("{origin}{path}?$skiptoken={next}"))
        ));
    }
    body.push_str("}}");
    Ok(body.into_bytes())
}
/// Existing-listener variant for race-free disposable tests.
pub async fn serve(listener: tokio::net::TcpListener, files: SimulatorFiles) -> Result<(), String> {
    use std::io::Read;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let limits = policy()?;
    let origin = format!(
        "http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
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
            let line = header.split(|b| *b == b'\r').next().unwrap_or_default();
            let line = std::str::from_utf8(line).unwrap_or_default();
            let (status, content, body) = match line
                .strip_prefix("GET ")
                .and_then(|rest| rest.strip_suffix(" HTTP/1.1"))
            {
                Some(target) => {
                    let (path, query) = target.split_once('?').unwrap_or((target, ""));
                    match simulator_file(path, &files) {
                        Some(file) => {
                            let file = std::fs::File::open(file).map_err(|e| e.to_string())?;
                            let mut record = Vec::new();
                            file.take(limits.http.response_bytes.get() as u64 + 1)
                                .read_to_end(&mut record)
                                .map_err(|e| e.to_string())?;
                            if record.len() > limits.http.response_bytes.get() {
                                return Err("Simulator response budget".into());
                            }
                            match simulator_page(&record, &origin, path, query) {
                                Ok(body) => ("200 OK", "application/json", body),
                                Err(_) => ("500 Internal Server Error", "text/plain", Vec::new()),
                            }
                        }
                        None => ("404 Not Found", "text/plain", Vec::new()),
                    }
                }
                None => ("405 Method Not Allowed", "text/plain", Vec::new()),
            };
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {content}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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
