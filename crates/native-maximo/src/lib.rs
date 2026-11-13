//! Read-only IBM Maximo asset adapter (REST/JSON "lean" API on the OSLC servlet).
//! Built from IBM's public Maximo REST API Guide; not proven on a real system.
//! Every request parameter and mapped field is cited in
//! connectors/native-maximo/README.md. Only this package knows Maximo names.
use kyubi_core::{adapter::*, business::IdentityPart, connection_setup::SetupAdapter};
use kyubi_ingest_json::{
    business_reader::Limits,
    plugin::read::PageBinding,
    plugin::{Operation, ProtocolError},
    snapshot::{JsonSnapshot, SnapshotSettings},
};
use serde_json::{Value, json};
use std::path::Path;
/// Package-owned field mapping, never a host default.
pub const MAPPING: &[u8] = include_bytes!("../../../connectors/native-maximo/mapping.json");
/// Package-owned example settings, including the declared entity kind.
pub const SETTINGS: &str = include_str!("../../../connectors/native-maximo/settings.json");
/// Object structure read (guide: Query (GET) / Selecting).
pub const OBJECT_STRUCTURE: &str = "mxapiasset";
/// Attributes requested with `oslc.select` (guide: Query (GET) / Selecting).
/// `href`, `_rowstamp` and `status_description` are added by the server.
pub const SELECT: &str = "assetnum,siteid,description,location,status,changedate";
/// The guide says there is no default sort order, so paging needs one
/// (guide: Query (GET) / Sorting and paging).
pub const ORDER_BY: &str = "+siteid,+assetnum";
/// Explicit source and runtime budgets.
pub fn policy() -> Result<Limits, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-maximo/policy.toml"
    ))
    .map_err(|e| e.to_string())
}
/// The installed package advertises the existing business-v1 capability.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter =
        toml::from_str(include_str!("../../../connectors/native-maximo/setup.toml"))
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
    // The server announces no API version in these responses; this label names
    // only the request shape implemented here.
    manifest.protocols = vec!["maximo-os-lean-json".into()];
    Ok(manifest)
}
/// Exact profile hash covers selectors, source binding and mapping bytes.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let part = |key: &str| {
        IdentityPart::new(settings[key].as_str().ok_or("Missing binding")?)
            .map_err(|e| e.to_string())
    };
    if settings["entity_kind"] != "asset" {
        return Err("Only the asset entity kind is implemented".into());
    }
    let digest = serde_json::to_vec(&json!({"settings":settings,"mapping":std::str::from_utf8(MAPPING).map_err(|_|"Invalid mapping")?,"select":SELECT,"order":ORDER_BY})).map_err(|e|e.to_string())?;
    Ok(PageBinding {
        scope: part("scope")?,
        instance: part("instance")?,
        entity_kind: part("entity_kind")?,
        config_digest: kyubi_core::business::payload_digest(&digest).map_err(|e| e.to_string())?,
    })
}
fn page_number(value: &str) -> Option<u64> {
    if value.is_empty() || value.starts_with('0') || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}
/// Relative GET plan: `{route}/os/mxapiasset?lean=1&oslc.select=..&oslc.orderBy=..
/// &oslc.pageSize=..[&oslc.where=..][&pageno=N]`. No header, method or URL is chosen here.
pub fn plan(settings: &Value, cursor: &Value) -> Result<Value, ProtocolError> {
    let invalid = || ProtocolError::Document;
    let route = settings["route"].as_str().ok_or_else(invalid)?;
    if !matches!(route, "oslc" | "api") {
        return Err(invalid());
    }
    let size = settings["page_size"].as_str().ok_or_else(invalid)?;
    let limit = policy().map_err(|_| invalid())?.page.entities.get() as u64;
    if page_number(size).is_none_or(|n| n > limit) {
        return Err(invalid());
    }
    let mut query = vec![
        json!({"name":"lean","value":"1"}),
        json!({"name":"oslc.select","value":SELECT}),
        json!({"name":"oslc.orderBy","value":ORDER_BY}),
        json!({"name":"oslc.pageSize","value":size}),
    ];
    match settings["where"].as_str() {
        Some("") | None => {}
        Some(clause) => query.push(json!({"name":"oslc.where","value":clause})),
    }
    match cursor {
        Value::Null => {}
        Value::String(token) if page_number(token).is_some_and(|n| n >= 2) => {
            query.push(json!({"name":"pageno","value":token}));
        }
        _ => return Err(invalid()),
    }
    Ok(json!({"path":[route,"os",OBJECT_STRUCTURE],"query":query}))
}
/// Continuation from `responseInfo.nextPage.href`. Only its `pageno` value is
/// kept, and it must be `responseInfo.pagenum + 1`; the link's host is never
/// followed, so a rewritten public URI cannot redirect the read.
pub fn next_page(body: &[u8]) -> Result<Option<String>, ProtocolError> {
    let invalid = || ProtocolError::Document;
    let root: Value = serde_json::from_slice(body).map_err(|_| invalid())?;
    let info = root.get("responseInfo").ok_or_else(invalid)?;
    let Some(next) = info.get("nextPage") else {
        return Ok(None);
    };
    let href = next["href"].as_str().ok_or_else(invalid)?;
    let current = info["pagenum"].as_u64().ok_or_else(invalid)?;
    let query = href
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .ok_or_else(invalid)?;
    let mut found = None;
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("pageno=") {
            if found.is_some() {
                return Err(invalid());
            }
            found = Some(value);
        }
    }
    let value = found.ok_or_else(invalid)?;
    let number = page_number(value).ok_or_else(invalid)?;
    if Some(number) != current.checked_add(1) {
        return Err(invalid());
    }
    Ok(Some(value.to_owned()))
}
/// Package-specific plan/selector interpretation on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = || ProtocolError::Document;
    match operation {
        Operation::Describe => Ok(
            json!({"plugin_id":"native-maximo","plugin_version":env!("CARGO_PKG_VERSION"),"capabilities":["plan_read","decode_page"]}),
        ),
        Operation::PlanRead => plan(&params["settings"], &params["cursor"]),
        Operation::DecodePage => {
            let settings = &params["settings"];
            let policy = policy().map_err(|_| invalid())?;
            let binding = binding(settings).map_err(|_| invalid())?;
            let selector = SnapshotSettings {
                records: "/member".into(),
                identity: "/href".into(),
            };
            let decoder =
                JsonSnapshot::new(selector, binding, policy.page, policy.mapping.path_depth)
                    .map_err(|_| invalid())?;
            let body = params["body"].as_str().ok_or_else(invalid)?.as_bytes();
            let page = decoder.decode(body).map_err(|_| invalid())?;
            let next = next_page(body)?;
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
/// Loopback-only disposable Maximo stand-in built from the public guide. It
/// serves the record file (one object, or an array paged by `oslc.pageSize`)
/// under `member`, with `responseInfo` paging links. It accepts GET only.
/// With `apikey` set, a request without that exact `apikey` header gets 401.
pub async fn simulate(address: &str, record: &Path, apikey: Option<String>) -> Result<(), String> {
    use tokio::net::TcpListener;
    let address: std::net::SocketAddr = address.parse().map_err(|_| "Invalid simulator address")?;
    if !address.ip().is_loopback() {
        return Err("Simulator requires loopback".into());
    }
    let listener = TcpListener::bind(address)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "READY http://{}/maximo/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    serve(listener, record, apikey).await
}
fn decode_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = text.get(index + 1..index + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                index += 2;
            }
            byte => out.push(byte),
        }
        index += 1;
    }
    String::from_utf8(out).ok()
}
fn respond(
    head: &[u8],
    record: &Path,
    apikey: Option<&str>,
    limit: usize,
) -> (&'static str, Vec<u8>) {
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
    if let Some(expected) = apikey {
        let sent = lines.find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("apikey").then(|| value.trim())
        });
        if sent != Some(expected) {
            return ("401 Unauthorized", Vec::new());
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if !matches!(
        path,
        "/maximo/oslc/os/mxapiasset" | "/maximo/api/os/mxapiasset"
    ) {
        return ("404 Not Found", Vec::new());
    }
    let mut params = std::collections::BTreeMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(name), Some(value)) = (decode_component(name), decode_component(value)) else {
            return ("400 Bad Request", Vec::new());
        };
        if params.insert(name, value).is_some() {
            return ("400 Bad Request", Vec::new());
        }
    }
    // Only the lean (namespace-free) JSON form is simulated.
    if params.get("lean").map(String::as_str) != Some("1") {
        return ("400 Bad Request", Vec::new());
    }
    let size = match params.get("oslc.pageSize") {
        Some(value) => match page_number(value) {
            Some(size) => size as usize,
            None => return ("400 Bad Request", Vec::new()),
        },
        None => usize::MAX,
    };
    let number = match params.get("pageno") {
        Some(value) => match page_number(value) {
            Some(number) => number as usize,
            None => return ("400 Bad Request", Vec::new()),
        },
        None => 1,
    };
    let Ok(file) = std::fs::File::open(record) else {
        return ("500 Internal Server Error", Vec::new());
    };
    let mut text = String::new();
    if std::io::Read::read_to_string(&mut std::io::Read::take(file, limit as u64 + 1), &mut text)
        .is_err()
        || text.len() > limit
    {
        return ("500 Internal Server Error", Vec::new());
    }
    let members: Vec<&serde_json::value::RawValue> = match text.trim_start().as_bytes().first() {
        Some(b'[') => match serde_json::from_str(&text) {
            Ok(members) => members,
            Err(_) => return ("500 Internal Server Error", Vec::new()),
        },
        _ => match serde_json::from_str(&text) {
            Ok(member) => vec![member],
            Err(_) => return ("500 Internal Server Error", Vec::new()),
        },
    };
    let start = (number - 1).saturating_mul(size).min(members.len());
    let end = start.saturating_add(size).min(members.len());
    let page = members[start..end]
        .iter()
        .map(|member| member.get())
        .collect::<Vec<_>>()
        .join(",");
    let origin = format!("http://localhost{path}");
    let next = if end < members.len() {
        let mut link = format!("{origin}?pageno={}", number + 1);
        for (name, value) in params.iter().filter(|(name, _)| *name != "pageno") {
            link.push_str(&format!("&{name}={}", encode_component(value)));
        }
        format!(r#""nextPage":{{"href":{}}},"#, json!(link))
    } else {
        String::new()
    };
    let body = format!(
        r#"{{"member":[{page}],"href":{},"responseInfo":{{{next}"href":{},"pagenum":{number}}}}}"#,
        json!(origin),
        json!(format!("{origin}?{query}"))
    );
    ("200 OK", body.into_bytes())
}
fn encode_component(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}
/// Existing-listener variant for race-free disposable tests.
pub async fn serve(
    listener: tokio::net::TcpListener,
    record: &Path,
    apikey: Option<String>,
) -> Result<(), String> {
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
            let (status, body) = respond(
                &header,
                record,
                apikey.as_deref(),
                limits.http.response_bytes.get(),
            );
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
#[cfg(test)]
mod tests {
    use super::*;
    fn settings() -> Value {
        serde_json::from_str(SETTINGS).unwrap_or_default()
    }
    #[test]
    fn plan_names_documented_parameters_only() -> Result<(), String> {
        let plan = plan(&settings(), &Value::Null).map_err(|e| e.to_string())?;
        assert_eq!(plan["path"], json!(["oslc", "os", "mxapiasset"]));
        let names: Vec<_> = plan["query"]
            .as_array()
            .ok_or("query")?
            .iter()
            .map(|q| q["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            names,
            ["lean", "oslc.select", "oslc.orderBy", "oslc.pageSize"]
        );
        let next = super::plan(&settings(), &json!("2")).map_err(|e| e.to_string())?;
        assert_eq!(next["query"][4], json!({"name":"pageno","value":"2"}));
        for bad in [json!("1"), json!("02"), json!("x"), json!(3)] {
            assert!(super::plan(&settings(), &bad).is_err());
        }
        let mut wrong = settings();
        wrong["route"] = json!("../admin");
        assert!(super::plan(&wrong, &Value::Null).is_err());
        wrong = settings();
        wrong["page_size"] = json!("1000");
        assert!(super::plan(&wrong, &Value::Null).is_err());
        Ok(())
    }
    #[test]
    fn next_link_must_follow_current_page() {
        let page = |info: &str| format!(r#"{{"member":[],"responseInfo":{info}}}"#);
        let ok = page(
            r#"{"nextPage":{"href":"http://elsewhere/maximo/oslc/os/mxapiasset?pageno=2&lean=1"},"pagenum":1}"#,
        );
        assert_eq!(next_page(ok.as_bytes()), Ok(Some("2".into())));
        assert_eq!(next_page(page(r#"{"pagenum":3}"#).as_bytes()), Ok(None));
        for bad in [
            r#"{"nextPage":{"href":"http://h/x?pageno=1"},"pagenum":1}"#,
            r#"{"nextPage":{"href":"http://h/x?pageno=3"},"pagenum":1}"#,
            r#"{"nextPage":{"href":"http://h/x?pageno=2&pageno=2"},"pagenum":1}"#,
            r#"{"nextPage":{"href":"http://h/x?lean=1"},"pagenum":1}"#,
            r#"{"nextPage":{"href":"http://h/x?pageno=2"}}"#,
        ] {
            assert!(next_page(page(bad).as_bytes()).is_err(), "{bad}");
        }
        assert!(next_page(br#"{"member":[]}"#).is_err());
    }
}
