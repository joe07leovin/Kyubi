//! Package checks beyond the shared suite: OData V2 paging through `__next`,
//! the cost-item path, refused next links, headers and the citation table.
use kyubi_ingest_json::{
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    mapping::JsonMapping,
    plugin::{Operation, read::DecodedPage, read::ReadPlan},
};
use serde_json::{Value, json};

struct Simulator {
    runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    endpoint: String,
    transport: HttpReadTransport,
    _root: tempfile::TempDir,
}
impl Drop for Simulator {
    fn drop(&mut self) {
        self.server.abort();
    }
}
fn simulator(orders: &[u8], costs: &[u8]) -> Result<Simulator, String> {
    let limits = native_sap::policy()?;
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let files = native_sap::SimulatorFiles {
        equipment: None,
        orders: Some(root.path().join("orders.json")),
        costs: Some(root.path().join("costs.json")),
    };
    std::fs::write(files.orders.as_ref().ok_or("orders")?, orders).map_err(|e| e.to_string())?;
    std::fs::write(files.costs.as_ref().ok_or("costs")?, costs).map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let guard = runtime.enter();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let endpoint = format!(
        "http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
    let server = runtime.spawn(async move { native_sap::serve(listener, files).await });
    let transport = HttpReadTransport::new(
        HttpReadConfig {
            base_url: endpoint.clone(),
            headers: vec![("accept".into(), "application/json".into())],
            allow_loopback_http: true,
            trust: TrustRoots::System,
        },
        limits.http,
    )
    .map_err(|e| e.to_string())?;
    drop(guard);
    Ok(Simulator {
        runtime,
        server,
        endpoint,
        transport,
        _root: root,
    })
}
/// Every page of one traversal, as the shared reader would request them.
fn pages(sim: &Simulator, settings: &Value) -> Result<Vec<DecodedPage>, String> {
    let limits = native_sap::policy()?;
    let binding = native_sap::binding(settings)?;
    let mut cursor: Option<String> = None;
    let mut out = Vec::new();
    loop {
        let plan = native_sap::dispatch(
            Operation::PlanRead,
            json!({"settings":settings,"cursor":cursor}),
        )
        .map_err(|e| e.to_string())?;
        let plan = ReadPlan::decode(plan, limits.plan).map_err(|e| e.to_string())?;
        let response = sim
            .runtime
            .block_on(sim.transport.get(&plan))
            .map_err(|e| e.to_string())?;
        response.ensure_success().map_err(|e| e.to_string())?;
        let body = std::str::from_utf8(&response.body).map_err(|e| e.to_string())?;
        let page = native_sap::dispatch(
            Operation::DecodePage,
            json!({"settings":settings,"body":body}),
        )
        .map_err(|e| e.to_string())?;
        let page = DecodedPage::decode(page, &binding, limits.page).map_err(|e| e.to_string())?;
        cursor = page.next_token.clone();
        out.push(page);
        if cursor.is_none() || out.len() > 10 {
            return Ok(out);
        }
    }
}
fn settings(text: &str, endpoint: &str) -> Result<Value, String> {
    let mut value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    value["endpoint"] = json!(endpoint);
    Ok(value)
}

#[test]
fn orders_follow_next_link_across_pages_without_loss() -> Result<(), String> {
    let records = include_bytes!("../../../connectors/native-sap/record-orders.json");
    let sim = simulator(records, b"{}")?;
    let settings = settings(native_sap::SETTINGS_ORDERS, &sim.endpoint)?;
    let pages = pages(&sim, &settings)?;
    assert_eq!(pages.len(), 2, "three orders in pages of two");
    assert_eq!(pages[0].next_token.as_deref(), Some("$skiptoken=2"));
    let ids: Vec<_> = pages
        .iter()
        .flat_map(|page| page.submissions.iter())
        .map(|entry| entry.identity.external_id.as_str().to_owned())
        .collect();
    assert_eq!(ids, ["4000001", "4000002", "4000003"]);
    let limits = native_sap::policy()?;
    let mapping = JsonMapping::compile(native_sap::mapping_for(&settings)?, limits.mapping)
        .map_err(|e| e.to_string())?;
    let source: Vec<&serde_json::value::RawValue> =
        serde_json::from_slice(records).map_err(|e| e.to_string())?;
    for (entry, raw) in pages
        .iter()
        .flat_map(|page| page.submissions.iter())
        .zip(source)
    {
        assert_eq!(
            entry.payload,
            raw.get().as_bytes(),
            "exact source bytes kept"
        );
        let view = mapping.inspect(&entry.payload).map_err(|e| e.to_string())?;
        assert!(view.proposals.is_empty(), "{:?}", view.proposals);
    }
    Ok(())
}

#[test]
fn cost_items_read_through_parameterised_entity_and_navigation() -> Result<(), String> {
    let records = include_bytes!("../../../connectors/native-sap/record-costs.json");
    let sim = simulator(b"[]", records)?;
    let settings = settings(native_sap::SETTINGS_COSTS, &sim.endpoint)?;
    let plan = native_sap::plan(&settings, None)?;
    assert_eq!(
        plan["path"],
        json!([
            "sap",
            "opu",
            "odata",
            "sap",
            "API_MAINTENANCEORDER",
            "MaintOrderActlPlndCostItm(P_GLAccountHierarchy='DEMO-HIERARCHY')",
            "Set"
        ])
    );
    let pages = pages(&sim, &settings)?;
    assert_eq!(pages.len(), 1);
    let entry = pages[0].submissions.first().ok_or("Missing cost item")?;
    assert_eq!(entry.identity.external_id.as_str(), "sim:cost/4000001/0001");
    let limits = native_sap::policy()?;
    let view = JsonMapping::compile(native_sap::mapping_for(&settings)?, limits.mapping)
        .map_err(|e| e.to_string())?
        .inspect(&entry.payload)
        .map_err(|e| e.to_string())?;
    assert!(view.proposals.is_empty(), "{:?}", view.proposals);
    assert_eq!(
        view.mapped["amount"],
        json!({"value":"250.00","currency":"EUR"})
    );
    Ok(())
}

#[test]
fn first_request_selects_only_documented_fields() -> Result<(), String> {
    let mut settings: Value =
        serde_json::from_str(native_sap::SETTINGS_EQUIPMENT).map_err(|e| e.to_string())?;
    settings["sap_client"] = json!("100");
    let plan = native_sap::plan(&settings, None)?;
    assert_eq!(
        plan["path"],
        json!(["sap", "opu", "odata", "sap", "API_EQUIPMENT", "Equipment"])
    );
    assert_eq!(
        plan["query"],
        json!([
            {"name":"$select","value":"Equipment,ValidityEndDate,EquipmentName,EquipmentCategory,TechnicalObjectType,MaintenancePlant,FunctionalLocationLabelName,SuperordinateEquipment,Material,SerialNumber,AssetManufacturerName,GrossWeight,GrossWeightUnit,LastChangeDateTime"},
            {"name":"sap-client","value":"100"}
        ])
    );
    // A parameter value that would need escaping beyond quote doubling is refused.
    let mut costs: Value =
        serde_json::from_str(native_sap::SETTINGS_COSTS).map_err(|e| e.to_string())?;
    costs["parameters"]["P_GLAccountHierarchy"] = json!("0102/1000/SET");
    assert!(native_sap::plan(&costs, None).is_err());
    costs["parameters"]["P_GLAccountHierarchy"] = json!("O'NEIL");
    assert_eq!(
        native_sap::plan(&costs, None)?["path"][5],
        json!("MaintOrderActlPlndCostItm(P_GLAccountHierarchy='O''NEIL')")
    );
    Ok(())
}

#[test]
fn next_link_off_the_configured_resource_is_refused() -> Result<(), String> {
    let settings = settings(native_sap::SETTINGS_EQUIPMENT, "https://sap.example/")?;
    let page = |next: &str| json!({"d":{"results":[],"__next":next}}).to_string();
    let next = |link: &str| native_sap::next_token(&settings, page(link).as_bytes());
    assert_eq!(
        next("https://sap.example/sap/opu/odata/sap/API_EQUIPMENT/Equipment?$skiptoken=20")?,
        Some("$skiptoken=20".into())
    );
    assert_eq!(
        next("Equipment?$skiptoken=20")?,
        Some("$skiptoken=20".into())
    );
    for bad in [
        "https://other.example/sap/opu/odata/sap/API_EQUIPMENT/Equipment?$skiptoken=20",
        "http://sap.example/sap/opu/odata/sap/API_EQUIPMENT/Equipment?$skiptoken=20",
        "https://sap.example/sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder?$skiptoken=20",
        "https://sap.example/sap/opu/odata/sap/API_EQUIPMENT/Equipment",
        "https://user@sap.example/sap/opu/odata/sap/API_EQUIPMENT/Equipment?$skiptoken=20",
    ] {
        assert!(next(bad).is_err(), "{bad}");
    }
    let without_endpoint: Value =
        serde_json::from_str(native_sap::SETTINGS_EQUIPMENT).map_err(|e| e.to_string())?;
    assert!(
        native_sap::next_token(&without_endpoint, page("Equipment?$skiptoken=2").as_bytes())
            .is_err()
    );
    assert_eq!(
        native_sap::next_token(&settings, br#"{"d":{"results":[]}}"#)?,
        None
    );
    // The continuation repeats exactly the server's query on the same path.
    let plan = native_sap::plan(&settings, Some("$skiptoken=20&sap-client=100"))?;
    assert_eq!(
        plan["query"],
        json!([{"name":"$skiptoken","value":"20"},{"name":"sap-client","value":"100"}])
    );
    Ok(())
}

#[test]
fn authorization_headers_follow_the_rfcs() -> Result<(), String> {
    // RFC 7617 section 2 example.
    assert_eq!(
        native_sap::basic_authorization("Aladdin", "open sesame")?,
        "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
    );
    assert_eq!(native_sap::basic_authorization("a", "")?, "Basic YTo=");
    assert_eq!(native_sap::basic_authorization("ab", "")?, "Basic YWI6");
    assert!(native_sap::basic_authorization("a:b", "c").is_err());
    assert_eq!(
        native_sap::bearer_authorization("abc.def")?,
        "Bearer abc.def"
    );
    assert!(native_sap::bearer_authorization("abc def").is_err());
    assert!(native_sap::bearer_authorization("").is_err());
    Ok(())
}

#[test]
fn simulator_accepts_no_writes() -> Result<(), String> {
    use std::io::{Read, Write};
    let sim = simulator(b"[]", b"{}")?;
    let address = sim
        .endpoint
        .trim_start_matches("http://")
        .trim_end_matches('/');
    for request in [
        "POST /sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n",
        "GET /sap/opu/odata/sap/API_EQUIPMENT/Equipment HTTP/1.1\r\nHost: x\r\n\r\n",
    ] {
        let mut stream = std::net::TcpStream::connect(address).map_err(|e| e.to_string())?;
        stream
            .write_all(request.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut reply = String::new();
        stream
            .read_to_string(&mut reply)
            .map_err(|e| e.to_string())?;
        assert!(
            reply.starts_with("HTTP/1.1 405") || reply.starts_with("HTTP/1.1 404"),
            "{reply}"
        );
    }
    Ok(())
}

#[test]
fn every_mapped_field_and_selected_field_is_cited() -> Result<(), String> {
    let citations: Value = serde_json::from_slice(include_bytes!(
        "../../../connectors/native-sap/citations.json"
    ))
    .map_err(|e| e.to_string())?;
    let sources = citations["sources"].as_object().ok_or("sources")?;
    for (kind, mapping) in native_sap::MAPPINGS {
        let mapping: Value = serde_json::from_slice(mapping).map_err(|e| e.to_string())?;
        for rule in mapping["fields"].as_array().ok_or("fields")? {
            let name = rule["from"].as_str().ok_or("from")?.trim_start_matches('/');
            let entry = &citations["fields"][kind][name];
            let cited = entry["sources"]
                .as_array()
                .ok_or(format!("{kind}/{name} uncited"))?;
            assert!(!cited.is_empty(), "{kind}/{name}");
            for source in cited {
                let url = sources
                    .get(source.as_str().ok_or("source")?)
                    .and_then(|s| s["url"].as_str())
                    .ok_or(format!("{kind}/{name}: unknown source"))?;
                assert!(url.starts_with("https://"), "{url}");
            }
        }
    }
    Ok(())
}
