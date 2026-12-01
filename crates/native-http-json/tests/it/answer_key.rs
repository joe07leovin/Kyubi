//! The earlier Python openMAINT connector is the answer key for the openMAINT
//! profile: its frozen fixtures, and (when an interpreter is configured) the
//! connector itself, must produce the same business records as this generic
//! reader run over `connectors/native-openmaint`, field by field.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::common;
use common::{Rig, read_json};
use kyubi_ingest_json::{
    plugin::read::{DecodedPage, PageLimits, PlanLimits, ReadPlan},
    plugin_host::{PluginHost, ProcessSpec},
};
use native_http_json::{RestSettings, canonical};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::atomic::Ordering,
};

const PROFILE: &[u8] =
    include_bytes!("../../../../connectors/python-openmaint/tests/fixtures/host-profile.json");
const RESPONSE: &str =
    include_str!("../../../../connectors/python-openmaint/tests/fixtures/host-response.json");
const EXPECTED: &str =
    include_str!("../../../../connectors/python-openmaint/tests/fixtures/host-expected.json");
/// Every submission field except configuration attribution, which by the
/// business contract changes neither identity nor content.
const RECORD_FIELDS: [&str; 11] = [
    "version",
    "scope",
    "instance",
    "entity_kind",
    "external_id",
    "revision",
    "source_updated_at_ms",
    "operation",
    "payload_kind",
    "payload_hex",
    "content_digest",
];

fn folder() -> PathBuf {
    common::connectors().join("native-openmaint")
}
fn mapping() -> Vec<u8> {
    std::fs::read(folder().join("mapping.json")).unwrap()
}
/// A profile settings file as the collecting host hands it to the plugin.
fn settings(file: &str) -> Value {
    native_http_json::with_mapping(&read_json(&folder().join(file)).unwrap(), &mapping()).unwrap()
}
fn parsed(settings: &Value) -> RestSettings {
    RestSettings::parse(settings, &native_http_json::policy().unwrap()).unwrap()
}
fn native_host() -> PluginHost {
    PluginHost::new(
        ProcessSpec {
            executable: PathBuf::from(env!("CARGO_BIN_EXE_native-http-json")),
            arguments: vec![],
            environment: Default::default(),
            checked: Vec::new(),
        },
        native_http_json::policy().unwrap().process,
    )
    .unwrap()
}
fn plan_limits() -> PlanLimits {
    native_http_json::policy().unwrap().plan
}
fn page_limits() -> PageLimits {
    native_http_json::policy().unwrap().page
}
fn legacy_path(plan: &ReadPlan) -> String {
    let path: Vec<_> = plan.path.iter().map(|part| part.as_str()).collect();
    let query: Vec<_> = plan
        .query
        .iter()
        .map(|(name, value)| format!("{}={value}", name.as_str()))
        .collect();
    format!("{}?{}", path.join("/"), query.join("&"))
}
fn fields(page: &DecodedPage) -> Vec<Value> {
    page.submissions
        .iter()
        .map(|entry| serde_json::from_slice(&entry.encode().unwrap()).unwrap())
        .collect()
}
fn same_records(native: &[Value], python: &[Value]) {
    assert_eq!(native.len(), python.len(), "record count");
    for (native, python) in native.iter().zip(python) {
        for field in RECORD_FIELDS {
            assert_eq!(native[field], python[field], "field {field}");
        }
        // The durable log therefore recognises them as one record.
        let a = kyubi_ingest_json::decode(&serde_json::to_vec(native).unwrap()).unwrap();
        let b = kyubi_ingest_json::decode(&serde_json::to_vec(python).unwrap()).unwrap();
        assert_eq!(a.identity.digest(), b.identity.digest());
        assert_eq!(a.content_digest, b.content_digest);
    }
}
fn decode(settings: &Value, cursor: Option<&str>, body: &str) -> Result<DecodedPage, String> {
    native_http_json::decode(
        &parsed(settings),
        native_http_json::binding(settings)?,
        &native_http_json::policy()?,
        cursor,
        body.as_bytes(),
    )
}

#[tokio::test]
async fn frozen_fixtures_give_the_same_records_plan_and_cursor() {
    let expected: Value = serde_json::from_str(EXPECTED).unwrap();
    // The earlier profile digest is SHA-256 of the same canonical form.
    let profile = canonical::encode(serde_json::from_slice(PROFILE).unwrap(), 128).unwrap();
    assert_eq!(
        kyubi_adapter_contract::submission::payload_digest(profile.as_bytes())
            .unwrap()
            .to_string(),
        expected["profile_digest"]
    );
    let host = native_host();
    let settings = settings("settings.json");
    let plan = host
        .plan_read(
            "plan",
            &json!({"settings":settings,"cursor":null}),
            plan_limits(),
        )
        .await
        .unwrap();
    assert_eq!(legacy_path(&plan), expected["legacy_path"]);
    let binding = native_http_json::binding(&settings).unwrap();
    let page = host
        .decode_page(
            "decode",
            &json!({"settings":settings,"cursor":null,"body":RESPONSE}),
            &binding,
            page_limits(),
        )
        .await
        .unwrap();
    let native = fields(&page);
    same_records(&native, expected["submissions"].as_array().unwrap());
    for record in &native {
        assert_eq!(record["config_digest"], binding.config_digest.to_string());
    }
    assert_eq!(page.next_token.as_deref(), expected["next_token"].as_str());
    let next = host
        .plan_read(
            "next",
            &json!({"settings":settings,"cursor":page.next_token}),
            plan_limits(),
        )
        .await
        .unwrap();
    assert_eq!(
        legacy_path(&next),
        "classes/DemoAsset/cards?start=2&limit=2"
    );
}

/// The Python connector, run as its own read plugin, as a live answer key.
fn python_host() -> Option<PluginHost> {
    let python = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let paths = std::env::join_paths([
        root.join("connectors/python"),
        root.join("connectors/python-openmaint"),
    ])
    .unwrap();
    let environment = BTreeMap::from([
        (OsString::from("PYTHONPATH"), paths),
        (
            OsString::from("PYTHONDONTWRITEBYTECODE"),
            OsString::from("1"),
        ),
    ]);
    Some(
        PluginHost::new(
            ProcessSpec {
                executable: PathBuf::from(python),
                arguments: vec!["-P".into(), "-m".into(), "kyubi_openmaint.host".into()],
                environment,
                checked: Vec::new(),
            },
            kyubi_ingest_json::plugin_host::ProcessLimits {
                timeout_ms: NonZeroU64::new(10000).unwrap(),
                request_bytes: NonZeroUsize::new(1 << 20).unwrap(),
                response_bytes: NonZeroUsize::new(1 << 20).unwrap(),
                max_in_flight: NonZeroUsize::new(1).unwrap(),
            },
        )
        .unwrap(),
    )
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
/// Equivalent profiles: the earlier connector's and this profile's settings.
fn profiles(workflow: bool, page_size: u16) -> (Value, Value) {
    let mut python: Value = serde_json::from_slice(PROFILE).unwrap();
    let mut native = read_json(&folder().join(if workflow {
        "settings-instances.json"
    } else {
        "settings.json"
    }))
    .unwrap();
    python["page_size"] = json!(page_size);
    native["paging"]["limit"] = json!(page_size);
    // The same dataset as the earlier connector's profile.
    native["instance"] = python["connection"]["instance"].clone();
    if workflow {
        python["class_name"] = json!("CorrectiveMaint");
        python["connection"]["plugin"] = json!("openmaint_v3_process_instances");
        python["connection"]["resources"] = json!(["CorrectiveMaint"]);
    }
    (
        python,
        native_http_json::with_mapping(&native, &mapping()).unwrap(),
    )
}

#[tokio::test]
async fn live_python_connector_and_native_package_agree() {
    let python =
        python_host().unwrap_or_else(|| panic!("required Python fixture must be configured"));
    let native = native_host();
    let unusual = r#"{"_id":5,"_type":"DemoAsset","f":[1e16,1e-5,0.1,-0.0,1E2,1.50,123456789012345678901234567890,-0,2.5e-7,1.7976931348623157e308,5e-324,0.30000000000000004,100,1e15,123456.789e3],"s":"tab\t nl\n quote\" back\\ ctrl\u0001 del\u007f ls  é 😀 Café","n":null,"b":false,"e":[],"o":{"z":1,"a":{"y":2,"b":3},"":{}}}"#;
    let cases: Vec<(bool, u16, Option<String>, String)> = vec![
        (
            false,
            3,
            None,
            format!(r#"{{"success":true,"data":[{unusual}],"meta":{{"total":5}}}}"#),
        ),
        (
            false,
            2,
            None,
            r#"{"data":[{"_type":"DemoAsset","_id":7,"Code":"A"},{"_id":8,"_type":"DemoAsset"}],"success":true}"#.into(),
        ),
        (
            false,
            2,
            Some(r#"{"class":"DemoAsset","limit":2,"offset":2}"#.into()),
            r#"{"success":true,"data":[],"meta":{"total":null}}"#.into(),
        ),
        (
            false,
            2,
            Some(r#"{"class":"DemoAsset","limit":2,"offset":2}"#.into()),
            r#"{"success":true,"data":[{"_id":3,"_type":"DemoAsset"}],"meta":{"total":3}}"#.into(),
        ),
        (
            true,
            2,
            None,
            r#"{"success":true,"data":[{"_id":422907,"_type":"CorrectiveMaint","Code":"CM-Execution","_ProcessStatus_description":"Execution"}],"meta":{"total":3}}"#.into(),
        ),
    ];
    for (workflow, size, cursor, body) in cases {
        let (profile, settings) = profiles(workflow, size);
        let profile_bytes = serde_json::to_vec(&profile).unwrap();
        let digest = kyubi_adapter_contract::submission::payload_digest(
            canonical::encode(serde_json::from_slice(&profile_bytes).unwrap(), 128)
                .unwrap()
                .as_bytes(),
        )
        .unwrap()
        .to_string();
        let mut params = json!({"profile_hex":hex(&profile_bytes),"expected_profile_digest":digest,"token":cursor});
        let expected_plan = python
            .plan_read("plan", &params, plan_limits())
            .await
            .unwrap();
        let plan = native
            .plan_read(
                "plan",
                &json!({"settings":settings,"cursor":cursor}),
                plan_limits(),
            )
            .await
            .unwrap();
        assert_eq!(legacy_path(&plan), legacy_path(&expected_plan));
        params["response_hex"] = json!(hex(body.as_bytes()));
        let python_binding = kyubi_ingest_json::plugin::read::PageBinding {
            config_digest: digest.parse().unwrap(),
            ..native_http_json::binding(&settings).unwrap()
        };
        let expected = python
            .decode_page("decode", &params, &python_binding, page_limits())
            .await
            .unwrap();
        let page = native
            .decode_page(
                "decode",
                &json!({"settings":settings,"cursor":cursor,"body":body}),
                &native_http_json::binding(&settings).unwrap(),
                page_limits(),
            )
            .await
            .unwrap();
        same_records(&fields(&page), &fields(&expected));
        assert_eq!(page.next_token, expected.next_token);
    }
}

#[test]
fn refusals_match_the_earlier_connector() {
    let settings = settings("settings.json");
    let card = |id: &str| format!(r#"{{"_id":{id},"_type":"DemoAsset","Code":"P"}}"#);
    for body in [
        r#"{"success":false,"data":[]}"#.to_owned(),
        r#"{"success":true,"data":{}}"#.into(),
        r#"{"success":1,"data":[]}"#.into(),
        r#"{"success":true,"success":true,"data":[]}"#.into(),
        format!(r#"{{"success":true,"data":[{}]}}"#, card("true")),
        format!(r#"{{"success":true,"data":[{}]}}"#, card("1.0")),
        format!(r#"{{"success":true,"data":[{}]}}"#, card("0")),
        format!(r#"{{"success":true,"data":[{}]}}"#, card("\"1\"")),
        r#"{"success":true,"data":[{"_id":1,"_type":"Other"}]}"#.into(),
        format!(r#"{{"success":true,"data":[{},{}]}}"#, card("1"), card("1")),
        format!(
            r#"{{"success":true,"data":[{},{},{}]}}"#,
            card("1"),
            card("2"),
            card("3")
        ),
        r#"{"success":true,"data":[{"_id":1,"_type":"DemoAsset","x":{"a":1,"a":2}}]}"#.into(),
        r#"{"success":true,"data":[{"_id":1,"_type":"DemoAsset","x":1e400}]}"#.into(),
        r#"{"success":true,"data":[],"meta":{"total":true}}"#.into(),
        r#"{"success":true,"data":[],"meta":{"total":-1}}"#.into(),
        r#"{"success":true,"data":[],"meta":{"total":2}}"#.into(),
        r#"{"success":true,"data":[],"meta":null}"#.into(),
    ] {
        assert!(decode(&settings, None, &body).is_err(), "{body}");
    }
    for cursor in [
        "wrong",
        r#"{"class":"Other","limit":2,"offset":2}"#,
        r#"{"class":"DemoAsset","limit":2,"offset":true}"#,
        r#"{"class":"DemoAsset","limit":3,"offset":2}"#,
        r#"{"class":"DemoAsset","limit":2,"offset":0}"#,
        r#"{"process":"DemoAsset","limit":2,"offset":2}"#,
        r#"{"class":"DemoAsset","limit":2,"offset":2,"offset":4}"#,
    ] {
        assert!(
            native_http_json::plan(&parsed(&settings), Some(cursor)).is_err(),
            "{cursor}"
        );
    }
    // A server may cap pages: short does not mean done without a count.
    let capped = decode(
        &settings,
        None,
        &format!(
            r#"{{"success":true,"data":[{}],"meta":{{"total":3}}}}"#,
            card("1")
        ),
    )
    .unwrap();
    assert!(capped.next_token.is_some());
    let uncounted = decode(
        &settings,
        None,
        &format!(r#"{{"success":true,"data":[{}]}}"#, card("1")),
    )
    .unwrap();
    let end = decode(
        &settings,
        uncounted.next_token.as_deref(),
        r#"{"success":true,"data":[]}"#,
    )
    .unwrap();
    assert!(end.next_token.is_none());
    let limits = native_http_json::policy().unwrap();
    for change in [
        json!({"paging":{"style":"offset","offset_param":"start","limit_param":"limit","limit":0}}),
        json!({"headers":[{"name":"CMDBuild-Authorization","reference":"OPENMAINT_SESSION"}]}),
        json!({"bearer":"x"}),
        // The profile's own limits (policy data): page size 1..200 and a
        // class or process name of at most 128 identifier characters.
        json!({"paging":{"style":"offset","offset_param":"start","limit_param":"limit","limit":201}}),
        json!({"vars":{"class":"../sessions"}}),
        json!({"vars":{"class":"Demo Asset"}}),
        json!({"vars":{"class":"9Asset"}}),
        json!({"vars":{"class":"A".repeat(129)}}),
        json!({"vars":{}}),
    ] {
        let mut value = read_json(&folder().join("settings.json")).unwrap();
        for (key, item) in change.as_object().unwrap() {
            value[key] = item.clone();
        }
        assert!(RestSettings::parse(&value, &limits).is_err(), "{change}");
    }
    // At the limits the same settings are accepted.
    let mut value = read_json(&folder().join("settings.json")).unwrap();
    value["paging"]["limit"] = json!(200);
    value["vars"]["class"] = json!(format!("_{}", "a".repeat(127)));
    RestSettings::parse(&value, &limits).unwrap();
}

fn cards(n: u64, class: &str) -> Vec<Value> {
    (1..=n)
        .map(|id| json!({"_id":id,"_type":class,"Code":format!("P-{id:03}")}))
        .collect()
}

#[test]
fn pages_cards_and_ordered_workflow_instances_over_http() {
    let limits = native_http_json::policy().unwrap();
    for (file, class, kind) in [
        ("settings.json", "DemoAsset", "cmdbuild.card.DemoAsset"),
        (
            "settings-instances.json",
            "CorrectiveMaint",
            "cmdbuild.process.CorrectiveMaint",
        ),
    ] {
        let rig = Rig::new("native-openmaint", Some(file), Some(&cards(3, class)), true).unwrap();
        let settings = settings(file);
        let plan = native_http_json::plan(&parsed(&settings), None).unwrap();
        let plan = ReadPlan::decode(plan, limits.plan).unwrap();
        if class == "CorrectiveMaint" {
            assert_eq!(
                legacy_path(&plan),
                r#"processes/CorrectiveMaint/instances?start=0&limit=2&sort=[{"property": "_id", "direction": "ASC"}]"#
            );
        }
        let (result, ids) = rig.collect(&settings, &mapping(), &limits).unwrap();
        let report = result.unwrap();
        // 2 + 1: the stated total ends the walk without an empty page.
        assert_eq!(ids, ["1", "2", "3"]);
        assert_eq!(report.pages, 2);
        let (_, page) = rig.page(&settings, None).unwrap();
        for entry in &page.submissions {
            assert_eq!(entry.identity.entity_kind.as_str(), kind);
        }
    }
}

fn preview(rig: &Rig, session: Option<&str>) -> std::process::Output {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_native-http-json"));
    command
        .arg("--preview")
        .arg(env!("CARGO_BIN_EXE_native-http-json"))
        .arg(&rig.endpoint)
        .arg(folder().join("settings.json"))
        .arg(folder().join("mapping.json"))
        .env_remove("OPENMAINT_SESSION");
    if let Some(session) = session {
        command.env("OPENMAINT_SESSION", session);
    }
    command.output().unwrap()
}

#[test]
fn preview_reads_one_page_without_delivery() {
    let rig = Rig::new("native-openmaint", None, Some(&cards(3, "DemoAsset")), true).unwrap();
    let output = preview(&rig, Some("fixture-session"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        summary,
        json!({"scope":"demo-plant","instance":"maint-assets",
               "entity_kind":"cmdbuild.card.DemoAsset","page_records":2,"has_more":true})
    );
    assert_eq!(rig.requests.load(Ordering::SeqCst), 1);
}

#[test]
fn expired_session_fails_visibly_once_without_retry_or_echo() {
    let rig = Rig::new("native-openmaint", None, Some(&cards(3, "DemoAsset")), true).unwrap();
    let output = preview(&rig, Some("expired-fixture-secret"));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(error.contains("HTTP 401"), "{error}");
    assert!(error.contains("expired or invalid"), "{error}");
    assert!(error.contains("env:OPENMAINT_SESSION"), "{error}");
    assert!(!error.contains("expired-fixture-secret"));
    assert_eq!(rig.requests.load(Ordering::SeqCst), 1, "no retry");
    let missing = preview(&rig, None);
    let error = String::from_utf8_lossy(&missing.stderr);
    assert!(!missing.status.success());
    assert!(
        error.contains("Missing credential env:OPENMAINT_SESSION"),
        "{error}"
    );
    assert_eq!(
        rig.requests.load(Ordering::SeqCst),
        1,
        "no request without a session"
    );
}

#[test]
fn endpoint_outside_rest_v3_is_refused_before_any_request() {
    let rig = Rig::new("native-openmaint", None, None, true).unwrap();
    let settings = parsed(&settings("settings.json"));
    let refused = native_http_json::host::connect(
        &rig.runtime,
        &settings,
        "http://127.0.0.1:9/openmaint/services/rest/v4/",
        &native_http_json::policy().unwrap(),
        &mut |r| common::resolve(r),
    );
    assert!(refused.is_err_and(|e| e.contains("/services/rest/v3/")));
    assert_eq!(rig.requests.load(Ordering::SeqCst), 0);
}
