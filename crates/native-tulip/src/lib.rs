//! Read-only Tulip Tables adapter (Tulip API v3, JSON over HTTPS).
//! Built from material Tulip publishes (its certified Power Platform connector
//! and its MCP server); not proven on a real system. Every request and mapped
//! field is cited in connectors/native-tulip/citations.json and README.md.
//! Only this package knows Tulip names.
use kyubi_core::{adapter::*, business::IdentityPart, connection_setup::SetupAdapter};
use kyubi_ingest_json::{
    business_reader::Limits,
    plugin::read::PageBinding,
    plugin::{Operation, ProtocolError},
    snapshot::{JsonSnapshot, SnapshotSettings},
};
use serde_json::{Value, json};
use std::path::Path;
/// Package-owned record mapping (entity kind `table_record`), never a host default.
pub const MAPPING: &[u8] = include_bytes!("../../../connectors/native-tulip/mapping.json");
/// Package-owned table-definition mapping (entity kind `table`).
pub const TABLE_MAPPING: &[u8] =
    include_bytes!("../../../connectors/native-tulip/mapping-tables.json");
/// Mapping per implemented entity kind.
pub const MAPPINGS: [(&str, &[u8]); 2] = [("table_record", MAPPING), ("table", TABLE_MAPPING)];
/// Example settings for table records.
pub const SETTINGS: &str = include_str!("../../../connectors/native-tulip/settings.json");
/// Example settings for table definitions.
pub const TABLE_SETTINGS: &str =
    include_str!("../../../connectors/native-tulip/settings-tables.json");
/// Documented maximum records per request (citations: mcp-list-records,
/// mcp-list-tables). One more than `max_records` is asked for, so a full
/// table can be told apart from a truncated one.
pub const API_PAGE_MAX: u64 = 100;
/// Explicit source and runtime budgets.
pub fn policy() -> Result<Limits, String> {
    toml::from_str(include_str!("../../../connectors/native-tulip/policy.toml"))
        .map_err(|e| e.to_string())
}
/// The installed package advertises the existing business-v1 capability.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter =
        toml::from_str(include_str!("../../../connectors/native-tulip/setup.toml"))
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
    // Responses announce no version. The documented base path is /api/v3; the
    // label names only the request shape implemented here.
    manifest.protocols = vec!["tulip-api-v3-tables-json".into()];
    Ok(manifest)
}
/// Mapping bytes for the declared entity kind.
pub fn mapping_for(kind: &str) -> Result<&'static [u8], String> {
    MAPPINGS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, bytes)| *bytes)
        .ok_or_else(|| "Only the table_record and table entity kinds are implemented".into())
}
/// Exact profile hash covers selectors, source binding and mapping bytes.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let part = |key: &str| {
        IdentityPart::new(settings[key].as_str().ok_or("Missing binding")?)
            .map_err(|e| e.to_string())
    };
    let kind = settings["entity_kind"].as_str().ok_or("Missing binding")?;
    let mapping = std::str::from_utf8(mapping_for(kind)?).map_err(|_| "Invalid mapping")?;
    let digest =
        serde_json::to_vec(&json!({"settings":settings,"mapping":mapping,"page_max":API_PAGE_MAX}))
            .map_err(|e| e.to_string())?;
    Ok(PageBinding {
        scope: part("scope")?,
        instance: part("instance")?,
        entity_kind: part("entity_kind")?,
        config_digest: kyubi_core::business::payload_digest(&digest).map_err(|e| e.to_string())?,
    })
}
/// Workspace and table ids become single path segments. Their character set is
/// not documented; this package accepts only letters, digits, `_` and `-`, so
/// nothing needs escaping and an id cannot change which resource is read.
fn path_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
/// `max_records` as text, 1 to 99 (the request asks for one more, at most 100).
pub fn max_records(settings: &Value) -> Option<u64> {
    let text = settings["max_records"].as_str()?;
    if text.is_empty() || text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|n| (1..API_PAGE_MAX).contains(n))
}
/// Relative GET plan: `[w/{workspace}/]tables?limit=N+1` or
/// `[w/{workspace}/]tables/{table_id}/records?limit=N+1`. No continuation is
/// accepted (see README, "Paging"). No header, method or host is chosen here.
pub fn plan(settings: &Value, cursor: &Value) -> Result<Value, ProtocolError> {
    let invalid = || ProtocolError::Document;
    if !cursor.is_null() {
        return Err(invalid());
    }
    let limit = max_records(settings).ok_or_else(invalid)? + 1;
    let mut path = Vec::new();
    match settings["workspace"].as_str() {
        Some("") => {}
        Some(workspace) if path_id(workspace) => path.extend(["w", workspace]),
        _ => return Err(invalid()),
    }
    path.push("tables");
    match (
        settings["entity_kind"].as_str(),
        settings["table_id"].as_str(),
    ) {
        (Some("table_record"), Some(table)) if path_id(table) => path.extend([table, "records"]),
        (Some("table"), Some("")) => {}
        _ => return Err(invalid()),
    }
    Ok(json!({"path":path,"query":[{"name":"limit","value":limit.to_string()}]}))
}
/// Package-specific plan/selector interpretation on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = || ProtocolError::Document;
    match operation {
        Operation::Describe => Ok(
            json!({"plugin_id":"native-tulip","plugin_version":env!("CARGO_PKG_VERSION"),"capabilities":["plan_read","decode_page"]}),
        ),
        Operation::PlanRead => plan(&params["settings"], &params["cursor"]),
        Operation::DecodePage => {
            let settings = &params["settings"];
            let policy = policy().map_err(|_| invalid())?;
            let binding = binding(settings).map_err(|_| invalid())?;
            let most = max_records(settings).ok_or_else(invalid)?;
            // Both responses are a JSON array of objects; each has a string `id`.
            let selector = SnapshotSettings {
                records: String::new(),
                identity: "/id".into(),
            };
            let decoder =
                JsonSnapshot::new(selector, binding, policy.page, policy.mapping.path_depth)
                    .map_err(|_| invalid())?;
            let body = params["body"].as_str().ok_or_else(invalid)?.as_bytes();
            if !body.trim_ascii_start().starts_with(b"[") {
                return Err(invalid());
            }
            let page = decoder.decode(body).map_err(|_| invalid())?;
            // More than max_records means the table holds more than one page can
            // carry. Refuse instead of delivering a silently truncated snapshot.
            if page.submissions.len() as u64 > most {
                return Err(invalid());
            }
            let submissions = page
                .submissions
                .iter()
                .map(|entry| {
                    let bytes = entry.encode().map_err(|_| invalid())?;
                    serde_json::from_slice::<Value>(&bytes).map_err(|_| invalid())
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"submissions":submissions,"next_token":null}))
        }
    }
}
/// What the loopback stand-in serves.
#[derive(Clone, Debug, Default)]
pub struct Simulated {
    /// Records of every table: one object or an array.
    pub records: std::path::PathBuf,
    /// Optional table definitions (a JSON array); without it `tables` is 404.
    pub tables: Option<std::path::PathBuf>,
    /// Expected `Authorization` header value; without it no check is made.
    pub authorization: Option<String>,
}
/// Loopback-only disposable Tulip stand-in built from the cited material. It
/// accepts GET only, under `/api/v3/` and `/api/v3/w/{workspace}/`, and only
/// the `limit` (1-100, default 10) and `offset` parameters.
pub async fn simulate(address: &str, files: Simulated) -> Result<(), String> {
    use tokio::net::TcpListener;
    let address: std::net::SocketAddr = address.parse().map_err(|_| "Invalid simulator address")?;
    if !address.ip().is_loopback() {
        return Err("Simulator requires loopback".into());
    }
    let listener = TcpListener::bind(address)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "READY http://{}/api/v3/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    serve(listener, files).await
}
fn read_capped(path: &Path, limit: usize) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(file, limit as u64 + 1), &mut text)
        .ok()?;
    (text.len() <= limit).then_some(text)
}
fn digits(value: &str) -> Option<usize> {
    if value.is_empty() || (value.len() > 1 && value.starts_with('0')) {
        return None;
    }
    value
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
}
fn respond(head: &[u8], files: &Simulated, limit: usize) -> (&'static str, Vec<u8>) {
    let Ok(head) = std::str::from_utf8(head) else {
        return ("400 Bad Request", Vec::new());
    };
    let mut lines = head.split("\r\n");
    let request = lines.next().unwrap_or("");
    let Some(target) = request
        .strip_prefix("GET ")
        .and_then(|rest| rest.strip_suffix(" HTTP/1.1"))
    else {
        return ("405 Method Not Allowed", Vec::new());
    };
    if let Some(expected) = &files.authorization {
        let sent = lines.find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("authorization")
                .then(|| value.trim())
        });
        if sent != Some(expected.as_str()) {
            return ("401 Unauthorized", Vec::new());
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let Some(rest) = path.strip_prefix("/api/v3/") else {
        return ("404 Not Found", Vec::new());
    };
    let mut parts: Vec<&str> = rest.split('/').collect();
    if parts.first() == Some(&"w") {
        if parts.len() < 2 || !path_id(parts[1]) {
            return ("404 Not Found", Vec::new());
        }
        parts.drain(..2);
    }
    let file = match parts.as_slice() {
        ["tables"] => match &files.tables {
            Some(file) => file,
            None => return ("404 Not Found", Vec::new()),
        },
        ["tables", table, "records"] if path_id(table) => &files.records,
        _ => return ("404 Not Found", Vec::new()),
    };
    let (mut size, mut offset) = (None, None);
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let slot = match name {
            "limit" => &mut size,
            "offset" => &mut offset,
            // sortOptions, filters, fields and the rest are documented but not
            // simulated; refuse rather than pretend to apply them.
            _ => return ("400 Bad Request", Vec::new()),
        };
        match digits(value) {
            Some(number) if slot.is_none() => *slot = Some(number),
            _ => return ("400 Bad Request", Vec::new()),
        }
    }
    let size = size.unwrap_or(10);
    if !(1..=API_PAGE_MAX as usize).contains(&size) {
        return ("400 Bad Request", Vec::new());
    }
    let Some(text) = read_capped(file, limit) else {
        return ("500 Internal Server Error", Vec::new());
    };
    let items: Vec<&serde_json::value::RawValue> = match text.trim_start().as_bytes().first() {
        Some(b'[') => match serde_json::from_str(&text) {
            Ok(items) => items,
            Err(_) => return ("500 Internal Server Error", Vec::new()),
        },
        _ => match serde_json::from_str(&text) {
            Ok(item) => vec![item],
            Err(_) => return ("500 Internal Server Error", Vec::new()),
        },
    };
    let start = offset.unwrap_or(0).min(items.len());
    let end = start.saturating_add(size).min(items.len());
    let page = items[start..end]
        .iter()
        .map(|item| item.get())
        .collect::<Vec<_>>()
        .join(",");
    ("200 OK", format!("[{page}]").into_bytes())
}
/// Existing-listener variant for race-free disposable tests.
pub async fn serve(listener: tokio::net::TcpListener, files: Simulated) -> Result<(), String> {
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
            let (status, body) = respond(&header, &files, limits.http.response_bytes.get());
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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
/// Basic Authorization header value, shared with the other business packages.
pub use kyubi_http_authorization::basic as basic_authorization;

#[cfg(test)]
mod tests {
    use super::*;
    fn settings(text: &str) -> Value {
        serde_json::from_str(text).unwrap_or_default()
    }
    #[test]
    fn plan_names_documented_parameters_only() -> Result<(), String> {
        let records = plan(&settings(SETTINGS), &Value::Null).map_err(|e| e.to_string())?;
        assert_eq!(records["path"], json!(["tables", "T1", "records"]));
        assert_eq!(records["query"], json!([{"name":"limit","value":"100"}]));
        let mut scoped = settings(SETTINGS);
        scoped["workspace"] = json!("DEFAULT");
        scoped["max_records"] = json!("5");
        let scoped = plan(&scoped, &Value::Null).map_err(|e| e.to_string())?;
        assert_eq!(
            scoped["path"],
            json!(["w", "DEFAULT", "tables", "T1", "records"])
        );
        assert_eq!(scoped["query"][0]["value"], json!("6"));
        let tables = plan(&settings(TABLE_SETTINGS), &Value::Null).map_err(|e| e.to_string())?;
        assert_eq!(tables["path"], json!(["tables"]));
        Ok(())
    }
    #[test]
    fn plan_refuses_unsafe_or_undocumented_settings() {
        let base = settings(SETTINGS);
        assert!(plan(&base, &json!("100")).is_err(), "no continuation");
        for (key, value) in [
            ("max_records", "100"),
            ("max_records", "0"),
            ("max_records", "07"),
            ("max_records", ""),
            ("table_id", "../admin"),
            ("table_id", "a/b"),
            ("table_id", ""),
            ("workspace", "x?y"),
            ("entity_kind", "completion"),
        ] {
            let mut wrong = base.clone();
            wrong[key] = json!(value);
            assert!(plan(&wrong, &Value::Null).is_err(), "{key}={value}");
        }
        let mut tables = settings(TABLE_SETTINGS);
        tables["table_id"] = json!("T1");
        assert!(plan(&tables, &Value::Null).is_err());
    }
}
