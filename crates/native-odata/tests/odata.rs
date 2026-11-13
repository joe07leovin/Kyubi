//! Generic checks beyond the shared suite: every profile read through the
//! simulator and the shared transport (paging through `__next`, exact bytes,
//! no unreviewed fields), key predicates, matrix parameters in a service
//! segment, refused next links, headers, profile loading and the citation
//! table of every profile folder.
mod common;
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
/// A simulator serving `records` at the request path of `settings`.
fn simulator(settings: &Value, records: &[u8]) -> Result<Simulator, String> {
    let limits = native_odata::policy()?;
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = root.path().join("records.json");
    std::fs::write(&file, records).map_err(|e| e.to_string())?;
    let routes = vec![native_odata::route(settings, file)?];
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
    let server = runtime.spawn(async move { native_odata::serve(listener, routes).await });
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
/// Every page of one traversal, as the shared reader would request them:
/// each plan passes the shared plan rule, each request the shared transport.
fn pages(sim: &Simulator, settings: &Value) -> Result<Vec<DecodedPage>, String> {
    let limits = native_odata::policy()?;
    let binding = native_odata::binding(settings)?;
    let mut cursor: Option<String> = None;
    let mut out = Vec::new();
    loop {
        let plan = native_odata::dispatch(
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
        let page = native_odata::dispatch(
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
/// A neutral example profile: no vendor, only the shape the package reads.
fn example(mapping: &str) -> Value {
    json!({"scope":"example","instance":"a","entity_kind":"item",
        "service":["odata","Example.svc"],"entity_set":"Items",
        "records":"/d/results","identity":"/Id","mapping_document":mapping})
}
const EXAMPLE_MAPPING: &str = r#"{"version":1,"fields":[
 {"from":"/__metadata","to":"/odata/metadata","required":false,"kind":"object"},
 {"from":"/Id","to":"/id","required":true,"kind":"string"},
 {"from":"/Name","to":"/label","required":false,"kind":"string"},
 {"from":"/Name","to":"/name_again","required":false,"kind":"string"}]}"#;

#[test]
fn every_profile_reads_its_records_through_the_shared_transport() -> Result<(), String> {
    let mut checked = 0;
    for (folder, name) in common::suites()? {
        let suite = common::json(&folder.join(&name))?;
        let records = std::fs::read(folder.join(suite["record"].as_str().ok_or("record")?))
            .map_err(|e| e.to_string())?;
        let source: Value = serde_json::from_slice(&records).map_err(|e| e.to_string())?;
        let source: Vec<Value> = match source {
            Value::Array(all) => all,
            one => vec![one],
        };
        let raw: Vec<Box<serde_json::value::RawValue>> =
            if records.trim_ascii_start().first() == Some(&b'[') {
                serde_json::from_slice(&records).map_err(|e| e.to_string())?
            } else {
                vec![serde_json::from_slice(&records).map_err(|e| e.to_string())?]
            };
        for profile in suite["profiles"].as_array().ok_or("profiles")? {
            let profile = profile.as_str().ok_or("profile")?;
            let settings = common::load(&folder, profile, None)?;
            let sim = simulator(&settings, &records)?;
            let mut settings = settings;
            settings["endpoint"] = json!(sim.endpoint);
            let pages = pages(&sim, &settings)?;
            let expected_pages = source.len().div_ceil(native_odata::SIMULATOR_PAGE).max(1);
            assert_eq!(pages.len(), expected_pages, "{profile}");
            let identity = settings["identity"].as_str().ok_or("identity")?;
            let ids: Vec<_> = pages
                .iter()
                .flat_map(|page| page.submissions.iter())
                .map(|entry| entry.identity.external_id.as_str().to_owned())
                .collect();
            let expected: Vec<_> = source
                .iter()
                .map(|value| value.pointer(identity).and_then(Value::as_str))
                .collect::<Option<Vec<_>>>()
                .ok_or("identity in record")?;
            assert_eq!(ids, expected, "{profile}: no loss, no reordering");
            let limits = native_odata::policy()?;
            let mapping =
                JsonMapping::compile(native_odata::mapping_for(&settings)?, limits.mapping)
                    .map_err(|e| e.to_string())?;
            for (entry, raw) in pages
                .iter()
                .flat_map(|page| page.submissions.iter())
                .zip(&raw)
            {
                assert_eq!(
                    entry.payload,
                    raw.get().as_bytes(),
                    "{profile}: exact bytes"
                );
                let view = mapping.inspect(&entry.payload).map_err(|e| e.to_string())?;
                assert!(view.proposals.is_empty(), "{profile}: {:?}", view.proposals);
            }
            checked += 1;
        }
    }
    assert!(checked > 0, "no profile found");
    Ok(())
}

#[test]
fn matrix_parameters_key_predicates_and_navigation() -> Result<(), String> {
    let mut settings = example(EXAMPLE_MAPPING);
    settings["service"] = json!(["odata", "Example.svc;v=2"]);
    settings["parameters"] = json!({"P_Key":"O'NEIL"});
    settings["navigation"] = json!("Set");
    let limits = native_odata::policy()?;
    let plan = native_odata::plan(&settings, None)?;
    assert_eq!(
        plan["path"],
        json!(["odata", "Example.svc;v=2", "Items(P_Key='O''NEIL')", "Set"])
    );
    // The shared plan rule accepts `;` and `=` in a segment.
    ReadPlan::decode(plan, limits.plan).map_err(|e| e.to_string())?;
    let route = native_odata::route(&settings, "unused".into())?;
    assert_eq!(
        route.path,
        "/odata/Example.svc;v=2/Items(P_Key='O''NEIL')/Set"
    );
    // A value that would need escaping beyond quote doubling is refused.
    settings["parameters"] = json!({"P_Key":"0102/1000/SET"});
    assert!(native_odata::plan(&settings, None).is_err());
    settings["parameters"] = json!({});
    assert!(native_odata::plan(&settings, None).is_err());
    Ok(())
}

#[test]
fn first_request_selects_only_mapped_fields_and_fixed_query() -> Result<(), String> {
    let mut settings = example(EXAMPLE_MAPPING);
    settings["query"] = json!([{"name":"client","value":"100"}]);
    let plan = native_odata::plan(&settings, None)?;
    assert_eq!(plan["path"], json!(["odata", "Example.svc", "Items"]));
    assert_eq!(
        plan["query"],
        json!([{"name":"$select","value":"Id,Name"},{"name":"client","value":"100"}])
    );
    settings["query"] = json!([{"name":"$select","value":"*"}]);
    assert!(native_odata::plan(&settings, None).is_err());
    let unloaded = json!({"service":["s"],"entity_set":"E"});
    assert!(native_odata::plan(&unloaded, None).is_err());
    Ok(())
}

#[test]
fn next_link_off_the_configured_resource_is_refused() -> Result<(), String> {
    let mut settings = example(EXAMPLE_MAPPING);
    settings["endpoint"] = json!("https://odata.example/");
    let page = |next: &str| json!({"d":{"results":[],"__next":next}}).to_string();
    let next = |link: &str| native_odata::next_token(&settings, page(link).as_bytes());
    assert_eq!(
        next("https://odata.example/odata/Example.svc/Items?$skiptoken=20")?,
        Some("$skiptoken=20".into())
    );
    assert_eq!(next("Items?$skiptoken=20")?, Some("$skiptoken=20".into()));
    for bad in [
        "https://other.example/odata/Example.svc/Items?$skiptoken=20",
        "http://odata.example/odata/Example.svc/Items?$skiptoken=20",
        "https://odata.example/odata/Other.svc/Items?$skiptoken=20",
        "https://odata.example/odata/Example.svc/Items",
        "https://user@odata.example/odata/Example.svc/Items?$skiptoken=20",
    ] {
        assert!(next(bad).is_err(), "{bad}");
    }
    let without_endpoint = example(EXAMPLE_MAPPING);
    assert!(
        native_odata::next_token(&without_endpoint, page("Items?$skiptoken=2").as_bytes()).is_err()
    );
    assert_eq!(
        native_odata::next_token(&settings, br#"{"d":{"results":[]}}"#)?,
        None
    );
    // A matrix parameter stays part of the resource the link must stay on.
    let mut versioned = settings.clone();
    versioned["service"] = json!(["odata", "Example.svc;v=2"]);
    let versioned_next = |link: &str| native_odata::next_token(&versioned, page(link).as_bytes());
    assert_eq!(
        versioned_next("https://odata.example/odata/Example.svc;v=2/Items?$skiptoken=4")?,
        Some("$skiptoken=4".into())
    );
    assert!(versioned_next("https://odata.example/odata/Example.svc/Items?$skiptoken=4").is_err());
    // The continuation repeats exactly the server's query on the same path.
    let plan = native_odata::plan(&settings, Some("$skiptoken=20&client=100"))?;
    assert_eq!(
        plan["query"],
        json!([{"name":"$skiptoken","value":"20"},{"name":"client","value":"100"}])
    );
    Ok(())
}

#[test]
fn profile_mapping_is_read_from_its_folder_only() -> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    std::fs::write(root.path().join("mapping.json"), EXAMPLE_MAPPING).map_err(|e| e.to_string())?;
    let mut settings = json!({"mapping":"mapping.json"});
    native_odata::attach_mapping(&mut settings, root.path(), 1 << 20)?;
    assert_eq!(
        native_odata::mapping_for(&settings)?,
        EXAMPLE_MAPPING.as_bytes()
    );
    // Inline mapping, a path outside the folder and an oversized file are refused.
    assert!(native_odata::attach_mapping(&mut settings, root.path(), 1 << 20).is_err());
    for name in ["../mapping.json", "sub/mapping.json", "..", "missing.json"] {
        let mut bad = json!({ "mapping": name });
        assert!(
            native_odata::attach_mapping(&mut bad, root.path(), 1 << 20).is_err(),
            "{name}"
        );
    }
    let mut small = json!({"mapping":"mapping.json"});
    assert!(native_odata::attach_mapping(&mut small, root.path(), 8).is_err());
    // A changed mapping is a new profile hash.
    let mut a = example(EXAMPLE_MAPPING);
    a["endpoint"] = json!("https://odata.example/");
    let mut b = a.clone();
    b["mapping_document"] = json!(EXAMPLE_MAPPING.replace("/label", "/title"));
    assert_ne!(
        native_odata::binding(&a)?.config_digest,
        native_odata::binding(&b)?.config_digest
    );
    Ok(())
}

#[test]
fn authorization_headers_follow_the_rfcs() -> Result<(), String> {
    // RFC 7617 section 2 example.
    assert_eq!(
        native_odata::basic_authorization("Aladdin", "open sesame")?,
        "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
    );
    assert_eq!(native_odata::basic_authorization("a", "")?, "Basic YTo=");
    assert_eq!(native_odata::basic_authorization("ab", "")?, "Basic YWI6");
    assert!(native_odata::basic_authorization("a:b", "c").is_err());
    assert_eq!(
        native_odata::bearer_authorization("abc.def")?,
        "Bearer abc.def"
    );
    assert!(native_odata::bearer_authorization("abc def").is_err());
    assert!(native_odata::bearer_authorization("").is_err());
    Ok(())
}

#[test]
fn simulator_accepts_no_writes() -> Result<(), String> {
    use std::io::{Read, Write};
    let sim = simulator(&example(EXAMPLE_MAPPING), b"[]")?;
    let address = sim
        .endpoint
        .trim_start_matches("http://")
        .trim_end_matches('/');
    for (request, status) in [
        (
            "POST /odata/Example.svc/Items HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 405",
        ),
        (
            "GET /odata/Other.svc/Items HTTP/1.1\r\nHost: x\r\n\r\n",
            "HTTP/1.1 404",
        ),
        (
            "GET /odata/Example.svc/Items HTTP/1.1\r\nHost: x\r\n\r\n",
            "HTTP/1.1 200",
        ),
    ] {
        let mut stream = std::net::TcpStream::connect(address).map_err(|e| e.to_string())?;
        stream
            .write_all(request.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut reply = String::new();
        stream
            .read_to_string(&mut reply)
            .map_err(|e| e.to_string())?;
        assert!(reply.starts_with(status), "{reply}");
    }
    Ok(())
}

/// Every profile folder has a citation table: each profile's request and
/// each mapped field cite at least one public page (https).
#[test]
fn every_profile_request_and_mapped_field_is_cited() -> Result<(), String> {
    let mut checked = 0;
    for (folder, profile) in common::profiles()? {
        let citations = common::json(&folder.join("citations.json"))?;
        let sources = citations["sources"].as_object().ok_or("sources")?;
        let cite = |what: &str, cited: &Value| -> Result<(), String> {
            let cited = cited
                .as_array()
                .filter(|list| !list.is_empty())
                .ok_or(format!("{}: {what} uncited", folder.display()))?;
            for source in cited {
                let url = sources
                    .get(source.as_str().ok_or("source")?)
                    .and_then(|s| s["url"].as_str())
                    .ok_or(format!("{what}: unknown source {source}"))?;
                assert!(url.starts_with("https://"), "{what}: {url}");
            }
            Ok(())
        };
        cite(&profile, &citations["profiles"][&profile]["sources"])?;
        let settings = common::load(&folder, &profile, None)?;
        let kind = settings["entity_kind"].as_str().ok_or("entity_kind")?;
        let mapping: Value = serde_json::from_slice(native_odata::mapping_for(&settings)?)
            .map_err(|e| e.to_string())?;
        for rule in mapping["fields"].as_array().ok_or("fields")? {
            let name = rule["from"].as_str().ok_or("from")?.trim_start_matches('/');
            cite(
                &format!("{kind}/{name}"),
                &citations["fields"][kind][name]["sources"],
            )?;
        }
        checked += 1;
    }
    assert!(checked > 0, "no profile found");
    Ok(())
}
