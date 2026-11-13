//! Tulip-specific behaviour beyond the shared suite: the documented request
//! shape, Basic auth, the no-truncation rule, table definitions, and that the
//! simulator (and so this package) never writes.
use kyubi_ingest_json::{
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    mapping::{FieldCause, JsonMapping},
    plugin::Operation,
    plugin::read::{DecodedPage, ReadPlan},
};
use serde_json::{Value, json};
const KEY: &str = "fixture-only-key";
const SECRET: &str = "fixture-only-secret";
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
    let tables = root.path().join("tables.json");
    std::fs::write(
        &tables,
        include_bytes!("../../../connectors/native-tulip/tables.json"),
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
    let files = native_tulip::Simulated {
        records: file,
        tables: Some(tables),
        authorization: Some(native_tulip::basic_authorization(KEY, SECRET)?),
    };
    let server = {
        let _guard = runtime.enter();
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        runtime.spawn(async move { native_tulip::serve(listener, files).await })
    };
    Ok(Sim {
        runtime,
        server,
        address,
        _root: root,
    })
}
fn transport(sim: &Sim, auth: Option<(&str, &str)>) -> Result<HttpReadTransport, String> {
    let _guard = sim.runtime.enter();
    let headers = match auth {
        Some((key, secret)) => vec![(
            "authorization".to_owned(),
            native_tulip::basic_authorization(key, secret)?,
        )],
        None => vec![],
    };
    HttpReadTransport::new(
        HttpReadConfig {
            base_url: format!("http://{}/api/v3/", sim.address),
            headers,
            allow_loopback_http: true,
            trust: TrustRoots::System,
        },
        native_tulip::policy()?.http,
    )
    .map_err(|e| e.to_string())
}
fn record(number: u32) -> Value {
    json!({"id":format!("WO-{number}"),"_sequenceNumber":number,"_createdAt":"2026-10-07T17:01:20-04:00","_updatedAt":"2026-10-07T17:05:02.125Z"})
}
fn settings(text: &str, most: &str) -> Result<Value, String> {
    let mut settings: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    settings["max_records"] = json!(most);
    Ok(settings)
}
/// Outer error: the test harness failed. Inner error: the read was refused.
fn read(
    sim: &Sim,
    transport: &HttpReadTransport,
    settings: &Value,
) -> Result<Result<DecodedPage, String>, String> {
    let limits = native_tulip::policy()?;
    let plan = native_tulip::dispatch(
        Operation::PlanRead,
        json!({"settings":settings,"cursor":null}),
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
    let page = match native_tulip::dispatch(
        Operation::DecodePage,
        json!({"settings":settings,"body":body}),
    ) {
        Ok(page) => page,
        Err(error) => return Ok(Err(error.to_string())),
    };
    let binding = native_tulip::binding(settings)?;
    Ok(Ok(
        DecodedPage::decode(page, &binding, limits.page).map_err(|e| e.to_string())?
    ))
}
#[test]
fn reads_every_record_up_to_max_and_keeps_exact_bytes() -> Result<(), String> {
    let records: Vec<Value> = (1..=5).map(record).collect();
    let sim = start(&records)?;
    let transport = transport(&sim, Some((KEY, SECRET)))?;
    for most in ["5", "99"] {
        let page = read(&sim, &transport, &settings(native_tulip::SETTINGS, most)?)??;
        assert!(page.next_token.is_none());
        let ids: Vec<_> = page
            .submissions
            .iter()
            .map(|s| s.identity.external_id.as_str().to_owned())
            .collect();
        assert_eq!(ids, ["WO-1", "WO-2", "WO-3", "WO-4", "WO-5"]);
        for (entry, original) in page.submissions.iter().zip(&records) {
            assert_eq!(
                serde_json::from_slice::<Value>(&entry.payload).map_err(|e| e.to_string())?,
                *original
            );
        }
    }
    // The workspace-scoped path of account API keys reaches the same records.
    let mut scoped = settings(native_tulip::SETTINGS, "5")?;
    scoped["workspace"] = json!("DEFAULT");
    assert_eq!(read(&sim, &transport, &scoped)??.submissions.len(), 5);
    Ok(())
}
#[test]
fn more_records_than_max_is_refused_not_truncated() -> Result<(), String> {
    let records: Vec<Value> = (1..=5).map(record).collect();
    let sim = start(&records)?;
    let transport = transport(&sim, Some((KEY, SECRET)))?;
    assert!(read(&sim, &transport, &settings(native_tulip::SETTINGS, "4")?)?.is_err());
    Ok(())
}
#[test]
fn missing_or_wrong_credentials_fail_visibly() -> Result<(), String> {
    let sim = start(&[record(1)])?;
    let settings = settings(native_tulip::SETTINGS, "10")?;
    for auth in [None, Some((KEY, "wrong")), Some(("other", SECRET))] {
        let refused = read(&sim, &transport(&sim, auth)?, &settings)?;
        assert!(refused.is_err_and(|e| e.contains("401")), "{auth:?}");
    }
    Ok(())
}
#[test]
fn simulator_refuses_writes_and_unsimulated_parameters() -> Result<(), String> {
    use std::io::{Read, Write};
    let sim = start(&[record(1)])?;
    let auth = native_tulip::basic_authorization(KEY, SECRET)?;
    let exchange = |request: String| -> Result<String, String> {
        let mut stream = std::net::TcpStream::connect(sim.address).map_err(|e| e.to_string())?;
        stream
            .write_all(request.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut reply = String::new();
        stream
            .read_to_string(&mut reply)
            .map_err(|e| e.to_string())?;
        Ok(reply.lines().next().unwrap_or_default().to_owned())
    };
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let status = exchange(format!(
            "{method} /api/v3/tables/T1/records HTTP/1.1\r\nAuthorization: {auth}\r\nContent-Length: 0\r\n\r\n"
        ))?;
        assert_eq!(status, "HTTP/1.1 405 Method Not Allowed", "{method}");
    }
    for target in [
        "/api/v3/tables/T1/records?limit=101",
        "/api/v3/tables/T1/records?limit=0",
        "/api/v3/tables/T1/records?limit=1&limit=2",
        "/api/v3/tables/T1/records?filters=%5B%5D",
    ] {
        let status = exchange(format!(
            "GET {target} HTTP/1.1\r\nAuthorization: {auth}\r\n\r\n"
        ))?;
        assert_eq!(status, "HTTP/1.1 400 Bad Request", "{target}");
    }
    let status = exchange(format!(
        "GET /api/v3/tables/T1/records?limit=1&offset=0 HTTP/1.1\r\nAuthorization: {auth}\r\n\r\n"
    ))?;
    assert_eq!(status, "HTTP/1.1 200 OK");
    Ok(())
}
#[test]
fn table_definitions_keep_undocumented_fields_raw() -> Result<(), String> {
    let sim = start(&[record(1)])?;
    let transport = transport(&sim, Some((KEY, SECRET)))?;
    let page = read(
        &sim,
        &transport,
        &settings(native_tulip::TABLE_SETTINGS, "99")?,
    )??;
    let entry = page.submissions.first().ok_or("table")?;
    assert_eq!(entry.identity.external_id.as_str(), "T1");
    assert_eq!(entry.identity.entity_kind.as_str(), "table");
    let limits = native_tulip::policy()?;
    let mapping = JsonMapping::compile(native_tulip::TABLE_MAPPING, limits.mapping)
        .map_err(|e| e.to_string())?;
    let report = mapping.inspect(&entry.payload).map_err(|e| e.to_string())?;
    assert_eq!(report.mapped["label"], json!("Work orders"));
    assert_eq!(report.mapped["columns"][0]["name"], json!("id"));
    let mut unmapped: Vec<_> = report
        .proposals
        .iter()
        .filter(|p| p.cause == FieldCause::Unmapped)
        .map(|p| p.path.clone())
        .collect();
    unmapped.sort();
    assert_eq!(
        unmapped,
        [
            "/createdAt",
            "/createdBy",
            "/importFamilyID",
            "/updatedAt",
            "/updatedBy",
            "/workspaceID"
        ]
    );
    Ok(())
}
#[test]
fn authorization_header_follows_rfc_7617() -> Result<(), String> {
    assert_eq!(
        native_tulip::basic_authorization("Aladdin", "open sesame")?,
        "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
    );
    assert!(native_tulip::basic_authorization("a:b", "c").is_err());
    assert!(native_tulip::basic_authorization("", "c").is_err());
    assert!(native_tulip::basic_authorization("a", "c\n").is_err());
    Ok(())
}
#[test]
fn installed_manifest_is_business_with_reference_only_credentials() -> Result<(), String> {
    let manifest = native_tulip::manifest("native-tulip".into(), "ab".repeat(32), 1)?;
    assert_eq!(
        manifest.resources,
        kyubi_core::adapter::ResourceKind::Business
    );
    assert_eq!(manifest.protocols, ["tulip-api-v3-tables-json"]);
    assert!(manifest.credentials.is_empty());
    for id in ["api_key", "api_secret"] {
        let field = manifest
            .setup
            .fields
            .iter()
            .find(|f| f.id == id)
            .ok_or(id)?;
        assert!(matches!(
            field.kind,
            kyubi_core::connection_setup::SetupValueKind::Reference
        ));
    }
    Ok(())
}
#[test]
fn every_request_and_mapped_field_cites_tulip_material() -> Result<(), String> {
    let citations: Value = serde_json::from_slice(include_bytes!(
        "../../../connectors/native-tulip/citations.json"
    ))
    .map_err(|e| e.to_string())?;
    let sources = citations["sources"].as_object().ok_or("sources")?;
    let check = |cited: &Value, what: &str| -> Result<(), String> {
        let cited = cited.as_array().ok_or(format!("{what} uncited"))?;
        // At least one reachable, Tulip-published source per entry.
        let mut reachable = 0;
        for source in cited {
            let url = sources
                .get(source.as_str().ok_or("source")?)
                .and_then(|s| s["url"].as_str())
                .ok_or(format!("{what}: unknown source"))?;
            assert!(url.starts_with("https://"), "{url}");
            reachable += usize::from(!url.starts_with("https://support.tulip.co/"));
        }
        assert!(reachable > 0, "{what}");
        Ok(())
    };
    for (kind, mapping) in native_tulip::MAPPINGS {
        let mapping: Value = serde_json::from_slice(mapping).map_err(|e| e.to_string())?;
        for rule in mapping["fields"].as_array().ok_or("fields")? {
            let name = rule["from"].as_str().ok_or("from")?.trim_start_matches('/');
            check(
                &citations["fields"][kind][name]["sources"],
                &format!("{kind}/{name}"),
            )?;
        }
        check(&citations["requests"][kind]["sources"], kind)?;
    }
    for request in ["auth", "base"] {
        check(&citations["requests"][request]["sources"], request)?;
    }
    Ok(())
}
