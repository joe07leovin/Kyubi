//! The stated choices of the generic reader, each exercised through a real
//! profile folder and its simulator: paging styles, credentials by reference,
//! login with a returned server, POST bodies, refusals and citations.
mod common;
use common::{Rig, read_json};
use kyubi_core::business::Revision;
use kyubi_ingest_json::traversal::TraversalError;
use native_http_json::{Profile, RestSettings, host, simulator};
use serde_json::{Value, json};

fn limits() -> Result<kyubi_ingest_json::business_reader::Limits, String> {
    native_http_json::policy()
}

/// The generic demo with another paging style; returns ids and page count.
fn demo_reads(paging: Value, pages: usize) -> Result<(), String> {
    // The simulator answers the same style.
    let mut answered = read_json(&common::connectors().join("native-rest-business/settings.json"))?;
    answered["paging"] = paging;
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = scratch.path().join("settings.json");
    std::fs::write(&file, answered.to_string()).map_err(|e| e.to_string())?;
    let rig = Rig::new(
        "native-rest-business",
        Some(file.to_str().ok_or("path")?),
        None,
        false,
    )?;
    let mapping = rig.mapping("mapping.json")?;
    let settings = rig.settings(file.to_str().ok_or("path")?, &mapping)?;
    let (result, ids) = rig.collect(&settings, &mapping, &limits()?)?;
    let report = result.map_err(|e| e.to_string())?;
    if ids != ["EQ-001", "EQ-002", "EQ-003"] || report.acknowledged != 3 || report.pages != pages {
        return Err(format!("Read {ids:?} in {} pages", report.pages));
    }
    Ok(())
}

#[test]
fn every_paging_style_reads_every_record() -> Result<(), String> {
    demo_reads(json!({"style":"none"}), 1)?;
    demo_reads(json!({"style":"next_link","next":"/links/next"}), 2)?;
    // Two full pages, then the empty page that ends the walk.
    demo_reads(
        json!({"style":"page","page_param":"page","size_param":"size","size":2,"first":1,"position":"/page"}),
        3,
    )?;
    demo_reads(
        json!({"style":"offset","offset_param":"offset","limit_param":"limit","limit":2,"position":"/offset"}),
        3,
    )?;
    // Unstated position: the offset asked for is the position.
    demo_reads(
        json!({"style":"offset","offset_param":"offset","limit_param":"limit","limit":2}),
        3,
    )?;
    // A stated total ends the walk without the empty page.
    demo_reads(
        json!({"style":"offset","offset_param":"offset","limit_param":"limit","limit":2,"total":"/meta/total"}),
        2,
    )
}

#[test]
fn page_walk_bounded_by_policy() -> Result<(), String> {
    let rig = Rig::new("native-rest-business", None, None, false)?;
    let mapping = rig.mapping("mapping.json")?;
    let settings = rig.settings("settings.json", &mapping)?;
    let mut limits = limits()?;
    limits.traversal.pages = std::num::NonZeroUsize::MIN.saturating_add(1);
    match rig.collect(&settings, &mapping, &limits)?.0 {
        Err(TraversalError::Budget) => Ok(()),
        _ => Err("Page budget was not enforced".into()),
    }
}

#[test]
fn settings_refuse_secrets_and_oversized_pages() -> Result<(), String> {
    let limits = limits()?;
    let base = read_json(&common::connectors().join("native-rest-business/settings.json"))?;
    let refused = [
        json!({"headers":[{"name":"Authorization","reference":"t0ken","prefix":"Bearer"}]}),
        json!({"headers":[{"name":"Authorization","basic":{"user":"env:U","password":"secret"}}]}),
        json!({"headers":[{"name":"Authorization","value":"t0ken","prefix":"Bearer"}]}),
        json!({"headers":[{"name":"X","value":"a","reference":"env:A"}]}),
        json!({"paging":{"style":"page","page_param":"page","size_param":"size","size":limits.page.entities.get()+1,"first":1}}),
        json!({"body":{"table":"x"}}),
        json!({"method":"post"}),
        json!({"records":"/data/{missing}"}),
        json!({"auth":{"header":"Authorization","token":"env:A"}}),
    ];
    for change in refused {
        let mut settings = base.clone();
        for (key, value) in change.as_object().ok_or("object")? {
            settings[key] = value.clone();
        }
        if RestSettings::parse(&settings, &limits).is_ok() {
            return Err(format!("Accepted {change}"));
        }
    }
    Ok(())
}

#[test]
fn native_revision_and_stated_position_checked() -> Result<(), String> {
    let limits = limits()?;
    let mut settings = native_http_json::with_mapping(
        &read_json(&common::connectors().join("native-rest-business/settings.json"))?,
        b"{}",
    )?;
    settings["revision"] = json!("/meta/version");
    let parsed = RestSettings::parse(&settings, &limits)?;
    let binding = || native_http_json::binding(&settings);
    let body = br#"{"items":[{"id":"EQ-001","meta":{"version":7}}],"page":1}"#;
    let page = native_http_json::decode(&parsed, binding()?, &limits, None, body)?;
    let entry = page.submissions.first().ok_or("No record")?;
    if !matches!(&entry.identity.revision, Revision::Native(v) if v.as_str() == "7")
        || entry.payload != br#"{"id":"EQ-001","meta":{"version":7}}"#
        || page.next_token.as_deref() != Some("2")
    {
        return Err("Native revision, exact bytes or next page wrong".into());
    }
    for bad in [
        &br#"{"items":[{"id":"EQ-001"}],"page":1}"#[..],
        br#"{"items":[{"id":"EQ-001","meta":{"version":7}}]}"#,
        br#"{"items":[{"id":"EQ-001","meta":{"version":7}}],"page":4}"#,
    ] {
        if native_http_json::decode(&parsed, binding()?, &limits, None, bad).is_ok() {
            return Err("Missing revision or wrong position accepted".into());
        }
    }
    Ok(())
}

#[test]
fn next_links_stay_on_origin_and_resource() -> Result<(), String> {
    use native_http_json::link_query;
    let path = ["api".to_owned(), "records".to_owned()];
    let origin = Some("https://erp.example:8443");
    for (link, origin) in [
        ("/api/records?cursor=a%2Bb", None),
        ("?cursor=x", None),
        ("https://erp.example:8443/api/records?page=2", origin),
    ] {
        link_query(link, &path, origin, None)?;
    }
    for (link, origin) in [
        ("https://other.example/api/records?page=2", origin),
        ("https://erp.example:8443/api/records?page=2", None),
        ("/api/users?page=2", None),
        ("/api/records", None),
        ("/api/records?page=2#x", None),
    ] {
        if link_query(link, &path, origin, None).is_ok() {
            return Err(format!("Accepted {link}"));
        }
    }
    let pairs = native_http_json::parse_query("cursor=a%2Bb&q=x+y")?;
    if pairs != [("cursor".into(), "a+b".into()), ("q".into(), "x y".into())] {
        return Err("Query decoding wrong".into());
    }
    Ok(())
}

fn maximo_asset(number: u32) -> Value {
    json!({"href":format!("http://localhost/maximo/oslc/os/mxapiasset/_QTYw{number}"),"_rowstamp":number.to_string(),"assetnum":format!("A{number}"),"siteid":"FLEET"})
}

#[test]
fn maximo_follows_next_page_without_an_empty_request() -> Result<(), String> {
    let assets: Vec<Value> = (1..=5).map(maximo_asset).collect();
    let rig = Rig::new("native-maximo", None, Some(&assets), true)?;
    let mapping = rig.mapping("mapping.json")?;
    let mut settings = rig.settings("real-settings.json", &mapping)?;
    settings["paging"]["size"] = json!(2);
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    let first = native_http_json::plan(&parsed, None)?;
    let names: Vec<&str> = first["query"]
        .as_array()
        .ok_or("query")?
        .iter()
        .filter_map(|q| q["name"].as_str())
        .collect();
    if names != ["lean", "oslc.select", "oslc.orderBy", "oslc.pageSize"] {
        return Err(format!("First request sent {names:?}"));
    }
    let (result, ids) = rig.collect(&settings, &mapping, &limits()?)?;
    let report = result.map_err(|e| e.to_string())?;
    // 2 + 2 + 1: the last page has no nextPage, so no empty page is asked for.
    if ids.len() != 5 || report.pages != 3 {
        return Err(format!("Read {} in {} pages", ids.len(), report.pages));
    }
    // Without the key the documented refusal message is shown.
    let demo = rig.settings("settings.json", &mapping)?;
    match rig.page(&demo, None) {
        Err(e) if e.contains("HTTP 401") && e.contains("apikey header reference") => Ok(()),
        other => Err(format!(
            "Missing key not refused visibly: {:?}",
            other.err()
        )),
    }
}

/// Vault's next URLs are paths from the server root; every part that pages
/// follows them to the end, the token goes as `Bearer` from a reference, and
/// a refused token is shown with the profile's own explanation.
#[test]
fn autodesk_vault_follows_server_root_next_urls() -> Result<(), String> {
    let versions: Vec<Value> = (1..=5)
        .map(|n| json!({"id":format!("10{n}"),"name":format!("P-10{n}.idw"),"version":n}))
        .collect();
    let rig = Rig::new("native-autodesk-vault", None, Some(&versions), true)?;
    let mapping = rig.mapping("mapping-file-versions.json")?;
    let mut settings = rig.settings("real-settings.json", &mapping)?;
    settings["endpoint"] = json!(rig.endpoint);
    let (result, ids) = rig.collect(&settings, &mapping, &limits()?)?;
    let report = result.map_err(|e| e.to_string())?;
    // Two per simulator page: 2 + 2 + 1, no request after the last next URL.
    if ids != ["101", "102", "103", "104", "105"] || report.pages != 3 {
        return Err(format!("Read {ids:?} in {} pages", report.pages));
    }
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    let sent = host::headers(&parsed.headers, &mut |r| common::resolve(r))?;
    if !sent.contains(&("Authorization".into(), "Bearer V:fixture-session".into())) {
        return Err(format!("Token header not sent as documented: {sent:?}"));
    }
    let demo = rig.settings("settings-file-versions.json", &mapping)?;
    match rig.page(&demo, None) {
        Err(e) if e.contains("HTTP 401") && e.contains("env: reference") => Ok(()),
        other => Err(format!(
            "Missing token not refused visibly: {:?}",
            other.err()
        )),
    }
}

/// The documents profile's endpoint is the folder (its URN holds `:`, which a
/// planned path segment may not); next links arrive percent-encoded and are
/// accepted only for that folder's search on the same origin.
#[test]
fn autodesk_docs_reads_a_folder_endpoint_through_encoded_next_links() -> Result<(), String> {
    let record = read_json(&common::connectors().join("native-autodesk-docs/record.json"))?;
    let versions: Vec<Value> = (1..=5)
        .map(|n| {
            let mut v = record.clone();
            v["id"] = json!(format!("urn:adsk.wipprod:fs.file:vf.Doc{n}?version={n}"));
            v
        })
        .collect();
    let rig = Rig::new("native-autodesk-docs", None, Some(&versions), true)?;
    let mapping = rig.mapping("mapping.json")?;
    let mut settings = rig.settings("real-settings.json", &mapping)?;
    settings["endpoint"] = json!(rig.endpoint);
    let (result, ids) = rig.collect(&settings, &mapping, &limits()?)?;
    let report = result.map_err(|e| e.to_string())?;
    if ids.len() != 5 || !ids[4].ends_with("Doc5?version=5") || report.pages != 3 {
        return Err(format!("Read {ids:?} in {} pages", report.pages));
    }
    let base = "/data/v1/projects/b.p/folders/urn:adsk.wipprod:fs.folder:co.f/";
    let search = vec!["search".to_owned()];
    let origin = Some("https://developer.api.autodesk.com");
    let encoded = "/data/v1/projects/b.p/folders/urn%3Aadsk.wipprod%3Afs.folder%3Aco.f/search?page%5Bnumber%5D=1";
    if native_http_json::link_query(encoded, &search, origin, Some(base))? != "page%5Bnumber%5D=1" {
        return Err("Encoded next link not accepted".into());
    }
    for refused in [
        "https://elsewhere.example/data/v1/projects/b.p/folders/urn%3Aadsk.wipprod%3Afs.folder%3Aco.f/search?page%5Bnumber%5D=1",
        "/data/v1/projects/b.p/folders/urn%3Aadsk.wipprod%3Afs.folder%3Aco.other/search?page%5Bnumber%5D=1",
    ] {
        if native_http_json::link_query(refused, &search, origin, Some(base)).is_ok() {
            return Err(format!("Next link accepted: {refused}"));
        }
    }
    let demo = rig.settings("settings.json", &mapping)?;
    match rig.page(&demo, None) {
        Err(e) if e.contains("HTTP 401") && e.contains("env: reference") => Ok(()),
        other => Err(format!(
            "Missing token not refused visibly: {:?}",
            other.err()
        )),
    }
}

#[test]
fn tulip_reads_past_one_request_by_offset() -> Result<(), String> {
    let records: Vec<Value> = (1..=150)
        .map(|n| json!({"id":format!("WO-{n}"),"_createdAt":"2026-10-07T17:01:20-04:00"}))
        .collect();
    let rig = Rig::new("native-tulip", None, Some(&records), true)?;
    let mapping = rig.mapping("mapping.json")?;
    let settings = rig.settings("real-settings.json", &mapping)?;
    let (result, ids) = rig.collect(&settings, &mapping, &limits()?)?;
    let report = result.map_err(|e| e.to_string())?;
    // 100 + 50, then the empty page: Tulip answers no position or total.
    if ids.len() != 150 || ids[0] != "WO-1" || ids[149] != "WO-150" || report.pages != 3 {
        return Err(format!("Read {} in {} pages", ids.len(), report.pages));
    }
    let demo = rig.settings("settings.json", &mapping)?;
    match rig.page(&demo, None) {
        Err(e) if e.contains("HTTP 401") && e.contains("tables:read") => Ok(()),
        other => Err(format!(
            "Missing Basic not refused visibly: {:?}",
            other.err()
        )),
    }
}

#[test]
fn tulip_table_definitions_keep_undocumented_fields_raw() -> Result<(), String> {
    let tables: Vec<Value> = serde_json::from_slice(
        &std::fs::read(common::connectors().join("native-tulip/tables.json"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let rig = Rig::new(
        "native-tulip",
        Some("settings-tables.json"),
        Some(&tables),
        false,
    )?;
    let mapping = rig.mapping("mapping-tables.json")?;
    let settings = rig.settings("settings-tables.json", &mapping)?;
    let (_, page) = rig.page(&settings, None)?;
    let compiled = kyubi_ingest_json::mapping::JsonMapping::compile(&mapping, limits()?.mapping)
        .map_err(|e| e.to_string())?;
    let entry = page.submissions.first().ok_or("No table")?;
    let report = compiled
        .inspect(&entry.payload)
        .map_err(|e| e.to_string())?;
    let unmapped: Vec<&str> = report.proposals.iter().map(|p| p.path.as_str()).collect();
    if entry.identity.external_id.as_str() != "T1" || !unmapped.contains(&"/importFamilyID") {
        return Err(format!("Table read wrong: {unmapped:?}"));
    }
    Ok(())
}

#[test]
fn emaint_logs_in_and_posts_the_documented_body() -> Result<(), String> {
    let rig = Rig::new("native-emaint", None, None, true)?;
    let mapping = rig.mapping("mapping.json")?;
    let settings = rig.settings("settings.json", &mapping)?;
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    let body = native_http_json::plan_body(&parsed, Some("100"))?.ok_or("No body")?;
    if body
        != json!({"table":"WORK","columns":"WO,WO_TYPE,DATE_WO,ADDDATE,TIME,ADDUSER,COMPID,BRIEF_DESC,WORK_DESC,WORKSTATUS,STATTYPE,ASSIGNID","sortBy":[{"field":"WO","dir":"asc"}],"offset":100,"count":100})
    {
        return Err(format!("Body {body}"));
    }
    let (result, ids) = rig.collect(&settings, &mapping, &limits()?)?;
    let report = result.map_err(|e| e.to_string())?;
    if ids != ["1001", "1002"] || report.pages != 2 {
        return Err(format!("Read {ids:?} in {} pages", report.pages));
    }
    // The login went to the endpoint; data goes to the returned server.
    let session = host::connect(&rig.runtime, &parsed, &rig.endpoint, &limits()?, &mut |r| {
        common::resolve(r)
    })?;
    if !session.base.ends_with("/api/v2/") {
        return Err(format!("Data base {}", session.base));
    }
    // This build plans the POST but the shared transport cannot send it.
    let plan = kyubi_ingest_json::plugin::read::ReadPlan::decode(
        native_http_json::plan(&parsed, None)?,
        limits()?.plan,
    )
    .map_err(|e| e.to_string())?;
    match rig.runtime.block_on(host::fetch(&session, &parsed, &plan)) {
        Err(e) if e == host::POST_GAP => Ok(()),
        _ => Err("POST was not refused with the stated gap".into()),
    }
}

#[test]
fn emaint_refusals_are_visible_and_name_the_reference() -> Result<(), String> {
    let rig = Rig::new("native-emaint", None, None, true)?;
    let mapping = rig.mapping("mapping.json")?;
    let settings = rig.settings("settings.json", &mapping)?;
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    // Wrong password: 401 at login.
    let refused = host::connect(&rig.runtime, &parsed, &rig.endpoint, &limits()?, &mut |r| {
        if r == "env:EMAINT_PASSWORD" {
            Ok("wrong".into())
        } else {
            common::resolve(r)
        }
    });
    match refused {
        Err(e) if e.contains("HTTP 401") && e.contains("https://api.x4.emaint.com/") => {}
        other => return Err(format!("Login refusal not visible: {:?}", other.err())),
    }
    // A data call with a token the server does not accept: 405.
    let base = rig.endpoint.clone() + "api/v2/";
    let (status, body) = rig.runtime.block_on(common::post(
        &base,
        "getAnyData",
        &[("Authorization".into(), "Bearer stale".into())],
        "{}",
    ))?;
    let message = host::refused(&parsed, status, native_http_json::Stage::Read);
    if status != 405
        || !message.contains("Authentication failure")
        || !String::from_utf8_lossy(&body).contains("Authentication failure")
    {
        return Err(format!("Data refusal: {status} {message}"));
    }
    // valid:false in an answer refuses the page with the far side's message.
    let bound = native_http_json::binding(&settings)?;
    let answer = br#"{"valid":false,"message":"No such table","data":{"WORK":[]}}"#;
    match native_http_json::decode(&parsed, bound, &limits()?, None, answer) {
        Err(e) if e.contains("No such table") => Ok(()),
        other => Err(format!("valid:false accepted: {:?}", other.err())),
    }
}

#[test]
fn login_server_must_be_https_and_allowed() -> Result<(), String> {
    let dir = common::connectors().join("native-emaint");
    let mut settings = read_json(&dir.join("settings.json"))?;
    settings["login"]["servers"] = json!(["https://customer.example"]);
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    let login = parsed.login.as_ref().ok_or("login")?;
    let https = "https://api.example/";
    if host::server_base(https, Some("https://customer.example"), login)?
        != "https://customer.example/api/v2/"
    {
        return Err("Server base wrong".into());
    }
    for bad in [
        "http://customer.example",
        "https://other.example",
        "https://customer.example@evil.example",
        "https://customer.example/?x",
        "",
    ] {
        if host::server_base(https, Some(bad), login).is_ok() {
            return Err(format!("Accepted server {bad}"));
        }
    }
    Ok(())
}

#[test]
fn installed_manifest_is_one_business_package_for_every_profile() -> Result<(), String> {
    let manifest = native_http_json::manifest("a".into(), "00".repeat(32), 1)?;
    if manifest.resources != kyubi_core::adapter::ResourceKind::Business
        || manifest.protocols != ["http-json-records"]
    {
        return Err("Manifest wrong".into());
    }
    // Every profile's settings parse against this one package's policy, and
    // two profiles never share a profile digest.
    let mut digests = std::collections::BTreeSet::new();
    for name in common::profiles()? {
        let dir = common::connectors().join(&name);
        let profile = Profile::load(&dir)?;
        let files = std::iter::once((profile.settings.clone(), profile.mapping.clone()))
            .chain(
                profile
                    .real_settings
                    .clone()
                    .map(|s| (s, profile.mapping.clone())),
            )
            .chain(
                profile
                    .entities
                    .iter()
                    .map(|e| (e.settings.clone(), e.mapping.clone())),
            );
        for (settings, mapping) in files {
            let value = read_json(&dir.join(&settings))?;
            RestSettings::parse(&value, &limits()?)
                .map_err(|e| format!("{name}/{settings}: {e}"))?;
            let mapping = std::fs::read(dir.join(&mapping)).map_err(|e| e.to_string())?;
            kyubi_ingest_json::mapping::JsonMapping::compile(&mapping, limits()?.mapping)
                .map_err(|e| format!("{name}: {e}"))?;
            let binding =
                native_http_json::binding(&native_http_json::with_mapping(&value, &mapping)?)?;
            if !digests.insert(binding.config_digest.to_string()) {
                return Err(format!("{name}/{settings} shares a profile digest"));
            }
        }
    }
    Ok(())
}

/// Every vendor profile cites each request and each mapped field to a
/// public page it names; a source marked unreachable never stands alone.
#[test]
fn every_request_and_mapped_field_is_cited() -> Result<(), String> {
    for name in common::profiles()? {
        let dir = common::connectors().join(&name);
        let profile = Profile::load(&dir)?;
        let Some(file) = &profile.citations else {
            if name == "native-rest-business" {
                continue; // The generic package's own loopback demo.
            }
            return Err(format!("{name} has no citations"));
        };
        let citations = read_json(&dir.join(file))?;
        let sources = citations["sources"].as_object().ok_or("sources")?;
        for (id, source) in sources {
            if !source["url"]
                .as_str()
                .is_some_and(|u| u.starts_with("https://"))
            {
                return Err(format!("{name}: source {id} has no https URL"));
            }
        }
        let check = |cited: &Value, what: &str| -> Result<(), String> {
            let ids = cited["sources"].as_array().filter(|a| !a.is_empty());
            let ids = ids.ok_or_else(|| format!("{name}: {what} is not cited"))?;
            let mut reachable = false;
            for id in ids {
                let source = sources
                    .get(id.as_str().unwrap_or_default())
                    .ok_or_else(|| format!("{name}: {what} cites unknown {id}"))?;
                reachable |= source["reachable"] != json!(false);
            }
            if !reachable || !cited["documented"].is_string() {
                return Err(format!("{name}: {what} has no reachable source or wording"));
            }
            Ok(())
        };
        let files = std::iter::once((profile.settings.clone(), profile.mapping.clone()))
            .chain(
                profile
                    .real_settings
                    .clone()
                    .map(|s| (s, profile.mapping.clone())),
            )
            .chain(
                profile
                    .entities
                    .iter()
                    .map(|e| (e.settings.clone(), e.mapping.clone())),
            );
        for (settings, mapping) in files {
            check(&citations["requests"][&settings], &settings)?;
            let parsed = RestSettings::parse(&read_json(&dir.join(&settings))?, &limits()?)?;
            if parsed.login.is_some() {
                check(&citations["requests"]["login"], "login")?;
            }
            let rules = read_json(&dir.join(&mapping))?;
            for rule in rules["fields"].as_array().ok_or("fields")? {
                let from = rule["from"].as_str().ok_or("from")?;
                check(
                    &citations["mappings"][&mapping][from],
                    &format!("{mapping} {from}"),
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn simulator_refuses_writes_and_other_methods() -> Result<(), String> {
    let rig = Rig::new("native-maximo", None, None, false)?;
    let base = rig.endpoint.clone();
    let (status, _) = rig
        .runtime
        .block_on(common::post(&base, "oslc/os/mxapiasset", &[], "{}"))?;
    if status != 405 {
        return Err(format!("POST answered {status}"));
    }
    let _ = simulator::TOKEN;
    Ok(())
}

/// A neutral OData V2 shaped example: no vendor, only the shape it reads.
fn odata_example() -> Value {
    json!({"scope":"example","instance":"a","entity_kind":"item",
        "list_path":["odata","Example.svc","Items"],"records":"/d/results","identity":"/Id",
        "select":{"param":"$select","except":["__metadata"]},
        "paging":{"style":"next_link","next":"/d/__next","endpoint_origin":true}})
}
const ODATA_MAPPING: &str = r#"{"version":1,"fields":[
 {"from":"/__metadata","to":"/odata/metadata","required":false,"kind":"object"},
 {"from":"/Id","to":"/id","required":true,"kind":"string"},
 {"from":"/Name","to":"/label","required":false,"kind":"string"},
 {"from":"/Name","to":"/name_again","required":false,"kind":"string"}]}"#;

#[test]
fn every_sap_part_reads_its_records_exactly_through_next_links() -> Result<(), String> {
    let dir = common::connectors().join("native-sap");
    let profile = Profile::load(&dir)?;
    let mut checked = 0;
    for run in profile.runs() {
        let rig = Rig::new("native-sap", Some(&run.settings), None, false)?;
        let mapping = rig.mapping(&run.mapping)?;
        let mut settings = rig.settings(&run.settings, &mapping)?;
        settings["endpoint"] = json!(rig.endpoint);
        let records = std::fs::read(dir.join(&run.record)).map_err(|e| e.to_string())?;
        let raw: Vec<Box<serde_json::value::RawValue>> =
            if records.trim_ascii_start().first() == Some(&b'[') {
                serde_json::from_slice(&records).map_err(|e| e.to_string())?
            } else {
                vec![serde_json::from_slice(&records).map_err(|e| e.to_string())?]
            };
        // The first request asks for exactly the mapped fields.
        let parsed = RestSettings::parse(&settings, &limits()?)?;
        let plan = native_http_json::plan(&parsed, None)?;
        let compiled =
            kyubi_ingest_json::mapping::JsonMapping::compile(&mapping, limits()?.mapping)
                .map_err(|e| e.to_string())?;
        if plan["query"][0]["name"] != "$select"
            || plan["query"][0]["value"]
                .as_str()
                .is_none_or(|v| v.contains("__metadata"))
        {
            return Err(format!("{}: first query {}", run.settings, plan["query"]));
        }
        let mut cursor: Option<String> = None;
        let mut payloads = Vec::new();
        let mut pages = 0;
        loop {
            let (_, page) = rig.page(&settings, cursor.as_deref())?;
            pages += 1;
            for entry in &page.submissions {
                let view = compiled
                    .inspect(&entry.payload)
                    .map_err(|e| e.to_string())?;
                if !view.proposals.is_empty() {
                    return Err(format!("{}: {:?}", run.settings, view.proposals));
                }
                payloads.push(entry.payload.clone());
            }
            cursor = page.next_token;
            if cursor.is_none() || pages > 10 {
                break;
            }
        }
        // Two records per simulator page: no loss, no reordering, exact bytes.
        let expected: Vec<Vec<u8>> = raw.iter().map(|r| r.get().as_bytes().to_vec()).collect();
        if payloads != expected || pages != raw.len().div_ceil(2).max(1) {
            return Err(format!(
                "{}: read {} in {pages} pages",
                run.settings,
                payloads.len()
            ));
        }
        checked += 1;
    }
    if checked != 5 {
        return Err(format!("{checked} SAP parts read"));
    }
    Ok(())
}

#[test]
fn key_predicates_quote_and_matrix_parameters_pass_the_shared_plan_rule() -> Result<(), String> {
    let mut settings = odata_example();
    settings["list_path"] = json!(["odata", "Example.svc;v=2", "Items(P_Key='{key}')", "Set"]);
    settings["vars"] = json!({"key":"O'NEIL"});
    settings["double_in_path"] = json!("'");
    let settings = native_http_json::with_mapping(&settings, ODATA_MAPPING.as_bytes())?;
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    let plan = native_http_json::plan(&parsed, None)?;
    if plan["path"] != json!(["odata", "Example.svc;v=2", "Items(P_Key='O''NEIL')", "Set"]) {
        return Err(format!("Path {}", plan["path"]));
    }
    kyubi_ingest_json::plugin::read::ReadPlan::decode(plan, limits()?.plan)
        .map_err(|e| e.to_string())?;
    // A value the shared plan rule cannot carry is refused, never escaped.
    let mut slash = settings.clone();
    slash["vars"] = json!({"key":"0102/1000/SET"});
    let parsed = RestSettings::parse(&slash, &limits()?)?;
    let plan = native_http_json::plan(&parsed, None)?;
    if kyubi_ingest_json::plugin::read::ReadPlan::decode(plan, limits()?.plan).is_ok() {
        return Err("A key holding / was accepted".into());
    }
    Ok(())
}

#[test]
fn select_is_built_from_the_mapping_only() -> Result<(), String> {
    let mut settings = odata_example();
    settings["query"] = json!([{"name":"sap-client","value":"100"}]);
    let with = native_http_json::with_mapping(&settings, ODATA_MAPPING.as_bytes())?;
    let plan = native_http_json::plan(&RestSettings::parse(&with, &limits()?)?, None)?;
    if plan["query"]
        != json!([{"name":"$select","value":"Id,Name"},{"name":"sap-client","value":"100"}])
    {
        return Err(format!("Query {}", plan["query"]));
    }
    // Without the host's select list nothing is planned; a fixed $select is refused.
    if native_http_json::plan(&RestSettings::parse(&settings, &limits()?)?, None).is_ok() {
        return Err("Planned without a select list".into());
    }
    settings["query"] = json!([{"name":"$select","value":"*"}]);
    if RestSettings::parse(&settings, &limits()?).is_ok() {
        return Err("Fixed $select accepted".into());
    }
    Ok(())
}

#[test]
fn odata_next_links_stay_on_the_endpoint_and_resource() -> Result<(), String> {
    let mut settings = native_http_json::with_mapping(&odata_example(), ODATA_MAPPING.as_bytes())?;
    settings["endpoint"] = json!("https://odata.example/");
    let next = |settings: &Value, link: &str| -> Result<Option<String>, String> {
        let parsed = RestSettings::parse(settings, &limits()?)?;
        let body = json!({"d":{"results":[],"__next":link}}).to_string();
        native_http_json::decode(
            &parsed,
            native_http_json::binding(settings)?,
            &limits()?,
            None,
            body.as_bytes(),
        )
        .map(|page| page.next_token)
    };
    for link in [
        "https://odata.example/odata/Example.svc/Items?$skiptoken=20",
        "Items?$skiptoken=20",
        "/odata/Example.svc/Items?$skiptoken=20",
    ] {
        if next(&settings, link)? != Some("$skiptoken=20".into()) {
            return Err(format!("Refused {link}"));
        }
    }
    for bad in [
        "https://other.example/odata/Example.svc/Items?$skiptoken=20",
        "http://odata.example/odata/Example.svc/Items?$skiptoken=20",
        "https://odata.example/odata/Other.svc/Items?$skiptoken=20",
        "https://odata.example/elsewhere/odata/Example.svc/Items?$skiptoken=20",
        "https://odata.example/odata/Example.svc/Items",
        "https://user@odata.example/odata/Example.svc/Items?$skiptoken=20",
    ] {
        if next(&settings, bad).is_ok() {
            return Err(format!("Accepted {bad}"));
        }
    }
    // A matrix parameter stays part of the resource the link must stay on.
    let mut versioned = settings.clone();
    versioned["list_path"] = json!(["odata", "Example.svc;v=2", "Items"]);
    if next(
        &versioned,
        "https://odata.example/odata/Example.svc/Items?$skiptoken=4",
    )
    .is_ok()
    {
        return Err("Link without the matrix parameter accepted".into());
    }
    if next(
        &versioned,
        "https://odata.example/odata/Example.svc;v=2/Items?$skiptoken=4",
    )? != Some("$skiptoken=4".into())
    {
        return Err("Versioned link refused".into());
    }
    // The continuation repeats exactly the server's query on the same path.
    let parsed = RestSettings::parse(&settings, &limits()?)?;
    let plan = native_http_json::plan(&parsed, Some("$skiptoken=20&sap-client=100"))?;
    if plan["query"]
        != json!([{"name":"$skiptoken","value":"20"},{"name":"sap-client","value":"100"}])
    {
        return Err(format!("Continuation {}", plan["query"]));
    }
    Ok(())
}
