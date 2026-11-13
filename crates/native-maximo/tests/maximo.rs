//! Maximo-specific behaviour beyond the shared suite: documented paging, the
//! apikey header, and that the simulator (and so this package) never writes.
use kyubi_ingest_json::{
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin::Operation,
    plugin::read::{DecodedPage, ReadPlan},
};
use serde_json::{Value, json};
const KEY: &str = "fixture-only-key";
struct Sim {
    runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    address: std::net::SocketAddr,
    _root: tempfile::TempDir,
}
impl Drop for Sim {
    fn drop(&mut self) {
        self.server.abort();
    }
}
fn start(records: &[Value]) -> Result<Sim, String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = root.path().join("records.json");
    std::fs::write(
        &file,
        serde_json::to_vec(records).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let server = {
        let _guard = runtime.enter();
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        runtime.spawn(async move { native_maximo::serve(listener, &file, Some(KEY.into())).await })
    };
    Ok(Sim {
        runtime,
        server,
        address,
        _root: root,
    })
}
fn transport(sim: &Sim, key: Option<&str>) -> Result<HttpReadTransport, String> {
    let _guard = sim.runtime.enter();
    HttpReadTransport::new(
        HttpReadConfig {
            base_url: format!("http://{}/maximo/", sim.address),
            headers: key
                .map(|k| ("apikey".to_owned(), k.to_owned()))
                .into_iter()
                .collect(),
            allow_loopback_http: true,
            trust: TrustRoots::System,
        },
        native_maximo::policy()?.http,
    )
    .map_err(|e| e.to_string())
}
fn asset(number: u32) -> Value {
    json!({"href":format!("http://localhost/maximo/oslc/os/mxapiasset/_ID{number}"),"_rowstamp":format!("{number}"),"assetnum":format!("A{number}"),"siteid":"FLEET"})
}
fn settings(size: &str) -> Result<Value, String> {
    let mut settings: Value =
        serde_json::from_str(native_maximo::SETTINGS).map_err(|e| e.to_string())?;
    settings["page_size"] = json!(size);
    Ok(settings)
}
fn read(
    sim: &Sim,
    transport: &HttpReadTransport,
    settings: &Value,
    cursor: Value,
) -> Result<Result<DecodedPage, String>, String> {
    let limits = native_maximo::policy()?;
    let plan = native_maximo::dispatch(
        Operation::PlanRead,
        json!({"settings":settings,"cursor":cursor}),
    )
    .map_err(|e| e.to_string())?;
    let plan = ReadPlan::decode(plan, limits.plan).map_err(|e| e.to_string())?;
    let response = sim
        .runtime
        .block_on(transport.get(&plan))
        .map_err(|e| e.to_string())?;
    if let Err(error) = response.ensure_success() {
        return Ok(Err(error.to_string()));
    }
    let body = std::str::from_utf8(&response.body).map_err(|e| e.to_string())?;
    let page = native_maximo::dispatch(
        Operation::DecodePage,
        json!({"settings":settings,"body":body}),
    )
    .map_err(|e| e.to_string())?;
    let binding = native_maximo::binding(settings)?;
    Ok(Ok(
        DecodedPage::decode(page, &binding, limits.page).map_err(|e| e.to_string())?
    ))
}
#[test]
fn pages_follow_documented_next_page_links() -> Result<(), String> {
    let records: Vec<Value> = (1..=5).map(asset).collect();
    let sim = start(&records)?;
    let transport = transport(&sim, Some(KEY))?;
    let settings = settings("2")?;
    let mut cursor = Value::Null;
    let mut seen = Vec::new();
    let mut pages = 0;
    loop {
        let page = read(&sim, &transport, &settings, cursor)??;
        pages += 1;
        for entry in &page.submissions {
            seen.push(entry.identity.external_id.as_str().to_owned());
            assert_eq!(
                serde_json::from_slice::<Value>(&entry.payload).map_err(|e| e.to_string())?,
                records[seen.len() - 1]
            );
        }
        match page.next_token {
            Some(token) => cursor = json!(token),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    let expected: Vec<String> = records
        .iter()
        .map(|r| r["href"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(seen, expected);
    Ok(())
}
#[test]
fn missing_or_wrong_api_key_fails_visibly() -> Result<(), String> {
    let sim = start(&[asset(1)])?;
    let settings = settings("2")?;
    for key in [None, Some("wrong")] {
        let result = read(&sim, &transport(&sim, key)?, &settings, Value::Null)?;
        assert!(result.is_err(), "{key:?} was accepted");
    }
    assert!(read(&sim, &transport(&sim, Some(KEY))?, &settings, Value::Null)?.is_ok());
    Ok(())
}
#[test]
fn simulator_refuses_every_write_method() -> Result<(), String> {
    use std::io::{Read, Write};
    let sim = start(&[asset(1)])?;
    for method in ["POST", "PATCH", "PUT", "DELETE"] {
        let mut stream = std::net::TcpStream::connect(sim.address).map_err(|e| e.to_string())?;
        write!(
            stream,
            "{method} /maximo/oslc/os/mxapiasset?lean=1 HTTP/1.1\r\nHost: x\r\napikey: {KEY}\r\nx-method-override: PATCH\r\nContent-Length: 0\r\n\r\n"
        )
        .map_err(|e| e.to_string())?;
        let mut reply = String::new();
        stream
            .read_to_string(&mut reply)
            .map_err(|e| e.to_string())?;
        assert!(reply.starts_with("HTTP/1.1 405"), "{method}: {reply}");
    }
    Ok(())
}
#[test]
fn installed_manifest_is_business_with_reference_only_key() -> Result<(), String> {
    let manifest = native_maximo::manifest("native-maximo".into(), "00".repeat(32), 1)?;
    assert_eq!(
        manifest.resources,
        kyubi_core::adapter::ResourceKind::Business
    );
    assert!(manifest.credentials.is_empty());
    let key = manifest
        .setup
        .fields
        .iter()
        .find(|f| f.id == "apikey")
        .ok_or("apikey field")?;
    assert!(matches!(
        key.kind,
        kyubi_core::connection_setup::SetupValueKind::Reference
    ));
    Ok(())
}
#[test]
fn every_mapped_field_cites_public_documentation() -> Result<(), String> {
    let mapping: Value =
        serde_json::from_slice(native_maximo::MAPPING).map_err(|e| e.to_string())?;
    let sources: Value = serde_json::from_str(include_str!(
        "../../../connectors/native-maximo/mapping-sources.json"
    ))
    .map_err(|e| e.to_string())?;
    let cited = sources["fields"].as_array().ok_or("fields")?;
    let rules = mapping["fields"].as_array().ok_or("rules")?;
    assert_eq!(rules.len(), cited.len());
    for rule in rules {
        let entry = cited
            .iter()
            .find(|c| c["from"] == rule["from"])
            .ok_or(format!("{} has no source", rule["from"]))?;
        let urls = entry["urls"].as_array().ok_or("urls")?;
        assert!(!urls.is_empty());
        assert!(urls.iter().all(|u| u.as_str().is_some_and(|u| {
            u.starts_with("https://ibm-maximo-dev.github.io/maximo-restapi-documentation/")
        })));
    }
    Ok(())
}
