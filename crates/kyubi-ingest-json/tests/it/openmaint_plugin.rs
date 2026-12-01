//! Real Rust host -> Python vendor plugin compatibility, without vendor HTTP.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::plugin::read::{PageBinding, PageLimits, PlanLimits};
use kyubi_ingest_json::plugin_host::{HostError, PluginHost, ProcessLimits, ProcessSpec};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    num::{NonZeroU8, NonZeroU64, NonZeroUsize},
    path::PathBuf,
};
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
#[tokio::test]
async fn extracted_vendor_plugin_preserves_pre_extraction_payloads_profile_and_cursor() {
    let python = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let paths = std::env::join_paths([
        root.join("connectors/python"),
        root.join("connectors/python-openmaint"),
    ])
    .unwrap();
    // Explicit source-checkout paths for this fixture only; installed deployments
    // use an isolated interpreter with the approved plugin/SDK packages installed.
    let environment = BTreeMap::from([
        (OsString::from("PYTHONPATH"), paths),
        (
            OsString::from("PYTHONDONTWRITEBYTECODE"),
            OsString::from("1"),
        ),
    ]);
    let host = PluginHost::new(
        ProcessSpec {
            executable: PathBuf::from(python),
            arguments: vec!["-P".into(), "-m".into(), "kyubi_openmaint.host".into()],
            environment,
            checked: Vec::new(),
        },
        ProcessLimits {
            timeout_ms: NonZeroU64::new(5000).unwrap(),
            request_bytes: NonZeroUsize::new(65536).unwrap(),
            response_bytes: NonZeroUsize::new(65536).unwrap(),
            max_in_flight: NonZeroUsize::new(1).unwrap(),
        },
    )
    .unwrap();
    let manifest = host.describe("vendor").await.unwrap();
    assert_eq!(manifest.plugin_id.as_str(), "openmaint-rest-v3");
    let profile =
        include_bytes!("../../../../connectors/python-openmaint/tests/fixtures/host-profile.json");
    let response =
        include_bytes!("../../../../connectors/python-openmaint/tests/fixtures/host-response.json");
    let expected: Value = serde_json::from_str(include_str!(
        "../../../../connectors/python-openmaint/tests/fixtures/host-expected.json"
    ))
    .unwrap();
    let mut params = json!({"profile_hex":hex(profile),"expected_profile_digest":expected["profile_digest"],"token":null});
    let plan_limits = PlanLimits {
        path_segments: NonZeroU8::new(8).unwrap(),
        query_parameters: NonZeroUsize::new(8).unwrap(),
        query_value_bytes: NonZeroUsize::new(256).unwrap(),
    };
    let plan = host
        .plan_read("first-plan", &params, plan_limits)
        .await
        .unwrap();
    assert_eq!(
        plan.path
            .iter()
            .map(|part| part.as_str())
            .collect::<Vec<_>>(),
        ["classes", "DemoAsset", "cards"]
    );
    assert_eq!(plan.query[0].1, "0");
    assert_eq!(plan.query[1].1, "2");
    let first =
        kyubi_ingest_json::decode(&serde_json::to_vec(&expected["submissions"][0]).unwrap())
            .unwrap();
    let binding = PageBinding {
        scope: first.identity.scope.clone(),
        instance: first.identity.instance.clone(),
        entity_kind: first.identity.entity_kind.clone(),
        config_digest: first.config_digest,
    };
    params["response_hex"] = hex(response).into();
    let page = host
        .decode_page(
            "decode",
            &params,
            &binding,
            PageLimits {
                entities: NonZeroUsize::new(10).unwrap(),
                payload_bytes: NonZeroUsize::new(4096).unwrap(),
                continuation_bytes: NonZeroUsize::new(256).unwrap(),
                json_depth: 128,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.submissions.len(), 2);
    for (actual, wire) in page
        .submissions
        .iter()
        .zip(expected["submissions"].as_array().unwrap())
    {
        let original = kyubi_ingest_json::decode(&serde_json::to_vec(wire).unwrap()).unwrap();
        assert_eq!(actual.payload, original.payload);
        assert_eq!(actual.identity, original.identity);
        assert_eq!(actual.config_digest, original.config_digest);
        assert_eq!(actual.content_digest, original.content_digest);
    }
    assert_eq!(page.next_token.as_deref(), expected["next_token"].as_str());
    params.as_object_mut().unwrap().remove("response_hex");
    params["token"] = page.next_token.unwrap().into();
    let next = host
        .plan_read("next-plan", &params, plan_limits)
        .await
        .unwrap();
    assert_eq!(next.query[0].1, "2");
    params["expected_profile_digest"] = "00".repeat(32).into();
    assert!(matches!(
        host.plan_read("stale", &params, plan_limits).await,
        Err(HostError::Exit)
    ));
}
