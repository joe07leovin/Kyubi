//! The stated choices of the generic reader, each exercised through a real
//! profile folder and its simulator: paging styles, credentials by reference,
//! login with a returned server, POST bodies, refusals and citations.
mod common;
use common::{Rig, read_json};
use kyubi_core::business::Revision;
use kyubi_ingest_json::traversal::TraversalError;
use native_rest_business::{Profile, RestSettings, host, simulator};
use serde_json::{Value, json};

fn limits() -> Result<kyubi_ingest_json::business_reader::Limits, String> {
    native_rest_business::policy()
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
    let mut settings = native_rest_business::with_mapping(
        &read_json(&common::connectors().join("native-rest-business/settings.json"))?,
        b"{}",
    )?;
    settings["revision"] = json!("/meta/version");
    let parsed = RestSettings::parse(&settings, &limits)?;
    let binding = || native_rest_business::binding(&settings);
    let body = br#"{"items":[{"id":"EQ-001","meta":{"version":7}}],"page":1}"#;
    let page = native_rest_business::decode(&parsed, binding()?, &limits, None, body)?;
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
        if native_rest_business::decode(&parsed, binding()?, &limits, None, bad).is_ok() {
            return Err("Missing revision or wrong position accepted".into());
        }
    }
    Ok(())
}

#[test]
fn next_links_stay_on_origin_and_resource() -> Result<(), String> {
    use native_rest_business::link_query;
    let path = ["api".to_owned(), "records".to_owned()];
    let origin = Some("https://erp.example:8443");
    for (link, origin) in [
        ("/api/records?cursor=a%2Bb", None),
        ("?cursor=x", None),
        ("https://erp.example:8443/api/records?page=2", origin),
    ] {
        link_query(link, &path, origin)?;
    }
    for (link, origin) in [
        ("https://other.example/api/records?page=2", origin),
        ("https://erp.example:8443/api/records?page=2", None),
        ("/api/users?page=2", None),
        ("/api/records", None),
        ("/api/records?page=2#x", None),
    ] {
        if link_query(link, &path, origin).is_ok() {
            return Err(format!("Accepted {link}"));
        }
    }
    let pairs = native_rest_business::parse_query("cursor=a%2Bb&q=x+y")?;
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
    let first = native_rest_business::plan(&parsed, None)?;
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
    let body = native_rest_business::plan_body(&parsed, Some("100"))?.ok_or("No body")?;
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
        native_rest_business::plan(&parsed, None)?,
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
    let message = host::refused(&parsed, status, native_rest_business::Stage::Read);
    if status != 405
        || !message.contains("Authentication failure")
        || !String::from_utf8_lossy(&body).contains("Authentication failure")
    {
        return Err(format!("Data refusal: {status} {message}"));
    }
    // valid:false in an answer refuses the page with the far side's message.
    let bound = native_rest_business::binding(&settings)?;
    let answer = br#"{"valid":false,"message":"No such table","data":{"WORK":[]}}"#;
    match native_rest_business::decode(&parsed, bound, &limits()?, None, answer) {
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
    let manifest = native_rest_business::manifest("a".into(), "00".repeat(32), 1)?;
    if manifest.resources != kyubi_core::adapter::ResourceKind::Business
        || manifest.protocols != ["rest-json-records"]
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
            let binding = native_rest_business::binding(&native_rest_business::with_mapping(
                &value, &mapping,
            )?)?;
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
