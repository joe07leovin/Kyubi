//! Read protocol and real child-process conformance; no installed vendor writes.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::plugin::{self, Manifest, Operation, ProtocolError};
use kyubi_ingest_json::plugin_host::{HostError, PluginHost, ProcessLimits, ProcessSpec};
use serde_json::json;
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
};
fn limits() -> ProcessLimits {
    ProcessLimits {
        timeout_ms: NonZeroU64::new(3000).unwrap(),
        request_bytes: NonZeroUsize::new(4096).unwrap(),
        response_bytes: NonZeroUsize::new(4096).unwrap(),
        max_in_flight: NonZeroUsize::new(1).unwrap(),
    }
}
#[test]
fn read_requests_have_stable_wire_bytes_and_bounded_serialization() {
    assert_eq!(plugin::encode_request("r1",Operation::DecodePage,&json!({"body":"héllo"}),4096).unwrap(),
        "{\"version\":1,\"request_id\":\"r1\",\"operation\":\"decode_page\",\"params\":{\"body\":\"héllo\"}}".as_bytes());
    assert_eq!(
        plugin::encode_request(
            "r1",
            Operation::Describe,
            &json!({"body":"x".repeat(100)}),
            32
        )
        .unwrap_err(),
        ProtocolError::Budget
    );
    assert!(plugin::encode_request("bad\nid", Operation::Describe, &json!({}), 4096).is_err());
}
#[test]
fn reply_validation_rejects_wrong_operation_version_identity_and_ambiguity() {
    let valid = br#"{"version":1,"request_id":"r1","operation":"describe","result":{"ok":true}}"#;
    assert_eq!(
        plugin::decode_reply(valid, "r1", Operation::Describe, 4096).unwrap(),
        json!({"ok":true})
    );
    assert_eq!(
        plugin::decode_reply(valid, "other", Operation::Describe, 4096).unwrap_err(),
        ProtocolError::Correlation
    );
    assert_eq!(
        plugin::decode_reply(valid, "r1", Operation::PlanRead, 4096).unwrap_err(),
        ProtocolError::Correlation
    );
    for invalid in [
        br#"{"version":1,"request_id":"r1","operation":"execute","result":{}}"#.as_slice(),
        br#"{"version":1,"version":1,"request_id":"r1","operation":"describe","result":{}}"#,
        br#"{"version":1,"request_id":"r1","operation":"describe","result":{"x":1,"x":2}}"#,
        br#"{"version":1,"request_id":"r1","operation":"describe","result":{},"extra":true}"#,
    ] {
        assert_eq!(
            plugin::decode_reply(invalid, "r1", Operation::Describe, 4096).unwrap_err(),
            ProtocolError::Document
        );
    }
    assert_eq!(
        plugin::decode_reply(
            br#"{"version":2,"request_id":"r1","operation":"describe","result":{}}"#,
            "r1",
            Operation::Describe,
            4096
        )
        .unwrap_err(),
        ProtocolError::Version
    );
    assert_eq!(
        plugin::decode_reply(valid, "r1", Operation::Describe, 1).unwrap_err(),
        ProtocolError::Budget
    );
}
#[test]
fn capabilities_never_grant_mutations_and_oversized_runtime_limits_do_not_panic() {
    let manifest = json!({"plugin_id":"vendor","plugin_version":"1","capabilities":["plan_read","decode_page"]});
    assert_eq!(Manifest::decode(manifest).unwrap().capabilities.len(), 2);
    for capabilities in [
        json!([]),
        json!(["plan_read", "plan_read"]),
        json!(["describe"]),
        json!(["execute"]),
    ] {
        assert!(
            Manifest::decode(
                json!({"plugin_id":"vendor","plugin_version":"1","capabilities":capabilities})
            )
            .is_err()
        );
    }
    let mut configured = limits();
    configured.max_in_flight = NonZeroUsize::new(usize::MAX).unwrap();
    let executable = std::env::current_exe().unwrap();
    assert!(matches!(
        PluginHost::new(
            ProcessSpec {
                executable,
                arguments: vec![],
                environment: BTreeMap::new(),
                checked: Vec::new(),
            },
            configured
        ),
        Err(HostError::Configuration)
    ));
}
fn process_host(configured: ProcessLimits) -> Option<PluginHost> {
    // Rust-only users need no Python installation. The explicit conformance
    // gate sets this path and exercises every child-process assertion below.
    let executable = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    Some(
        PluginHost::new(
            ProcessSpec {
                executable: PathBuf::from(executable),
                arguments: vec![
                    "-I".into(),
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/fixtures/read_plugin.py")
                        .into_os_string(),
                ],
                environment: BTreeMap::new(),
                checked: Vec::new(),
            },
            configured,
        )
        .unwrap(),
    )
}
#[tokio::test]
async fn python_fixture_proves_language_neutral_exchange_and_environment_isolation() {
    let host = process_host(limits())
        .unwrap_or_else(|| panic!("required Python fixture must be configured"));
    let manifest = host.describe("describe").await.unwrap();
    assert_eq!(manifest.plugin_id.as_str(), "fixture-vendor");
    let params = json!({"nested":{"source":"cmms","unicode":"héllo","integer":u64::MAX}});
    assert_eq!(
        host.call("decode", Operation::DecodePage, &params)
            .await
            .unwrap(),
        params
    );
    let result = host
        .call("ambient", Operation::PlanRead, &json!({"mode":"ambient"}))
        .await
        .unwrap();
    assert_eq!(result, json!({"secret_present":false}));
    use kyubi_ingest_json::plugin::read::{PageBinding, PageLimits, PlanLimits};
    let plan = host
        .plan_read(
            "typed-plan",
            &json!({"path":["objects"],"query":[]}),
            PlanLimits {
                path_segments: std::num::NonZeroU8::new(8).unwrap(),
                query_parameters: NonZeroUsize::new(8).unwrap(),
                query_value_bytes: NonZeroUsize::new(256).unwrap(),
            },
        )
        .await
        .unwrap();
    assert_eq!(plan.path[0].as_str(), "objects");
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/business/submission-v1.json"
    ))
    .unwrap();
    let expected = kyubi_ingest_json::decode(&serde_json::to_vec(&fixture).unwrap()).unwrap();
    let binding = PageBinding {
        scope: expected.identity.scope.clone(),
        instance: expected.identity.instance.clone(),
        entity_kind: expected.identity.entity_kind.clone(),
        config_digest: expected.config_digest,
    };
    let page = host
        .decode_page(
            "typed-page",
            &json!({"submissions":[fixture],"next_token":null}),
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
    assert_eq!(page.submissions[0].payload, expected.payload);
    assert_eq!(page.submissions[0].identity, expected.identity);
    assert_eq!(page.submissions[0].content_digest, expected.content_digest);
}
async fn ready(host: &PluginHost) {
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while host.available_capacity() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn process_timeout_capacity_oversize_exit_and_wrong_reply_fail_closed() {
    use std::future::Future;
    let mut configured = limits();
    configured.timeout_ms = NonZeroU64::new(500).unwrap();
    let host = process_host(configured)
        .unwrap_or_else(|| panic!("required Python fixture must be configured"));
    {
        let params = json!({"mode":"timeout"});
        let mut pending = std::pin::pin!(host.call("slow", Operation::PlanRead, &params));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(pending.as_mut().poll(&mut cx).is_pending());
        assert!(matches!(host.describe("busy").await, Err(HostError::Busy)));
        assert!(matches!(pending.await, Err(HostError::Timeout)));
    }
    ready(&host).await;
    assert!(host.describe("recovered").await.is_ok());
    assert!(matches!(
        host.call(
            "large",
            Operation::PlanRead,
            &json!({"mode":"overflow","bytes":5000})
        )
        .await,
        Err(HostError::Protocol(ProtocolError::Budget))
    ));
    ready(&host).await;
    assert!(matches!(
        host.call("exit", Operation::PlanRead, &json!({"mode":"fail"}))
            .await,
        Err(HostError::Exit)
    ));
    assert!(matches!(
        host.call("expected", Operation::PlanRead, &json!({"mode":"wrong_id"}))
            .await,
        Err(HostError::Protocol(ProtocolError::Correlation))
    ));
    {
        let params = json!({"mode":"timeout"});
        let mut pending = std::pin::pin!(host.call("cancel", Operation::PlanRead, &params));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(pending.as_mut().poll(&mut cx).is_pending());
    }
    ready(&host).await;
    assert!(host.describe("after-cancel").await.is_ok());
}
