//! Each paging style, token by reference, native revisions and policy bounds,
//! through the shared traversal, outbox and recovery with fixture receipts.
mod common;
use kyubi_core::business::Revision;
use kyubi_ingest_json::{
    business_reader::{self, Limits},
    delivery::DeliveryError,
    mapping::JsonMapping,
    outbox::Outbox,
    traversal::{TraversalError, TraversalReport},
};
use native_rest_business::SimPaging;
use serde_json::{Value, json};

const ALSO: &[u8] = include_bytes!("../../../connectors/native-rest-business/records.json");

fn settings(paging: Value) -> Result<Value, String> {
    let mut settings: Value =
        serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
    settings["paging"] = paging;
    Ok(settings)
}

/// Collect with fixture receipts; returns the report and delivered ids in order.
fn collect(
    rig: &common::Rig,
    settings: &Value,
    limits: &Limits,
) -> Result<(Result<TraversalReport, TraversalError>, Vec<String>), String> {
    let binding = native_rest_business::binding(settings)?;
    let mapping = JsonMapping::compile(native_rest_business::MAPPING, limits.mapping)
        .map_err(|e| e.to_string())?;
    let mut outbox = Outbox::open(
        &rig.root.path().join("outbox.db"),
        binding.scope.as_str(),
        binding.instance.as_str(),
        limits.outbox,
    )
    .map_err(|e| e.to_string())?;
    let mut ids = Vec::new();
    let mut seq = 0u64;
    let result = business_reader::collect(
        &rig.runtime,
        &rig.host,
        &rig.transport,
        &binding,
        settings,
        &mapping,
        limits,
        &mut outbox,
        |entry| {
            seq += 1;
            serde_json::to_vec(&json!({"version":1,"durable":true,"identity_digest":entry.key.identity.to_string(),"content_digest":entry.key.content.to_string(),"record_ref":{"log":"fixture/raw","seq":seq},"record_hash":"ab".repeat(32)})).map_err(|_| DeliveryError::Configuration)
        },
        |entry, _| ids.push(entry.identity.external_id.as_str().to_owned()),
        || false,
    );
    Ok((result, ids))
}

fn reads_all(paging: SimPaging, settings: Value, pages: usize) -> Result<(), String> {
    let rig = common::Rig::new(paging, Some(ALSO), None, None)?;
    let limits = native_rest_business::policy()?;
    let (result, ids) = collect(&rig, &settings, &limits)?;
    let report = result.map_err(|e| e.to_string())?;
    if ids != ["EQ-001", "EQ-002", "EQ-003"] || report.acknowledged != 3 || report.pages != pages {
        return Err(format!("Read {ids:?} in {} pages", report.pages));
    }
    Ok(())
}

#[test]
fn unpaged_list_reads_every_record() -> Result<(), String> {
    reads_all(SimPaging::None, settings(json!({"style":"none"}))?, 1)
}

#[test]
fn next_link_pages_read_every_record() -> Result<(), String> {
    reads_all(
        SimPaging::NextLink,
        settings(json!({"style":"next_link","next":"/links/next"}))?,
        2,
    )
}

#[test]
fn page_and_size_pages_read_every_record() -> Result<(), String> {
    // Two full pages, then the empty page that ends the walk.
    reads_all(
        SimPaging::Page,
        settings(
            json!({"style":"page","page_param":"page","size_param":"size","size":2,"first":1,"position":"/page"}),
        )?,
        3,
    )
}

#[test]
fn offset_and_limit_pages_read_every_record() -> Result<(), String> {
    reads_all(
        SimPaging::Offset,
        settings(
            json!({"style":"offset","offset_param":"offset","limit_param":"limit","limit":2,"position":"/offset"}),
        )?,
        3,
    )
}

#[test]
fn page_walk_bounded_by_policy() -> Result<(), String> {
    let rig = common::Rig::new(SimPaging::Page, Some(ALSO), None, None)?;
    let mut limits = native_rest_business::policy()?;
    limits.traversal.pages = std::num::NonZeroUsize::MIN.saturating_add(1);
    let settings: Value =
        serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
    match collect(&rig, &settings, &limits)?.0 {
        Err(TraversalError::Budget) => Ok(()),
        _ => Err("Page budget was not enforced".into()),
    }
}

#[test]
fn page_size_above_policy_refused() -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    let settings = settings(
        json!({"style":"page","page_param":"page","size_param":"size","size":limits.page.entities.get()+1,"first":1,"position":"/page"}),
    )?;
    match native_rest_business::RestSettings::parse(&settings, &limits) {
        Err(_) => Ok(()),
        Ok(_) => Err("Oversized page accepted".into()),
    }
}

#[test]
fn bearer_token_sent_and_required() -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    let settings: Value =
        serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
    let rig = common::Rig::new(
        SimPaging::Page,
        None,
        Some("t0ken"),
        Some(("Authorization", "Bearer t0ken")),
    )?;
    collect(&rig, &settings, &limits)?
        .0
        .map_err(|e| e.to_string())?;
    let refused = common::Rig::new(SimPaging::Page, None, Some("t0ken"), None)?;
    match collect(&refused, &settings, &limits)?.0 {
        Err(TraversalError::Source) => Ok(()),
        _ => Err("Missing token was not refused".into()),
    }
}

#[test]
fn inline_token_refused() -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    let mut settings: Value =
        serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
    settings["auth"] = json!({"header":"Authorization","prefix":"Bearer","token":"t0ken"});
    match native_rest_business::RestSettings::parse(&settings, &limits) {
        Err(_) => Ok(()),
        Ok(_) => Err("Inline token accepted".into()),
    }
}

#[test]
fn native_revision_from_pointer() -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    let mut settings: Value =
        serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
    settings["revision"] = json!("/meta/version");
    let parsed = native_rest_business::RestSettings::parse(&settings, &limits)?;
    let body = br#"{"items":[{"id":"EQ-001","meta":{"version":7}}],"page":1}"#;
    let page = native_rest_business::decode(
        &parsed,
        native_rest_business::binding(&settings)?,
        &limits,
        body,
    )?;
    let entry = page.submissions.first().ok_or("No record")?;
    if !matches!(&entry.identity.revision, Revision::Native(v) if v.as_str() == "7")
        || entry.payload != br#"{"id":"EQ-001","meta":{"version":7}}"#
        || page.next_token.as_deref() != Some("2")
    {
        return Err("Native revision, exact bytes or next page wrong".into());
    }
    let missing = br#"{"items":[{"id":"EQ-001"}],"page":1}"#;
    match native_rest_business::decode(
        &parsed,
        native_rest_business::binding(&settings)?,
        &limits,
        missing,
    ) {
        Err(_) => Ok(()),
        Ok(_) => Err("Record without revision accepted".into()),
    }
}

#[test]
fn page_without_position_refused() -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    let settings: Value =
        serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
    let parsed = native_rest_business::RestSettings::parse(&settings, &limits)?;
    match native_rest_business::decode(
        &parsed,
        native_rest_business::binding(&settings)?,
        &limits,
        br#"{"items":[{"id":"EQ-001"}]}"#,
    ) {
        Err(_) => Ok(()),
        Ok(_) => Err("Unstated page position accepted".into()),
    }
}

#[test]
fn next_links_stay_on_origin_and_resource() -> Result<(), String> {
    use native_rest_business::link_query;
    let path = ["api".to_owned(), "records".to_owned()];
    let origin = Some("https://erp.example:8443");
    let ok = [
        ("/api/records?cursor=a%2Bb", None),
        ("?cursor=x", None),
        ("https://erp.example:8443/api/records?page=2", origin),
    ];
    for (link, origin) in ok {
        link_query(link, &path, origin)?;
    }
    let refused = [
        ("https://other.example/api/records?page=2", origin),
        ("https://erp.example:8443/api/records?page=2", None),
        ("/api/users?page=2", None),
        ("/api/records", None),
        ("/api/records?page=2#x", None),
    ];
    for (link, origin) in refused {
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
