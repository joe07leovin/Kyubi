//! Rule write suggestions into a gateway inbox folder: one request per action across a
//! redelivery and a reopen, asked by the rule, on the gateway's policy in force; retracted,
//! expired, unusable and other actions are recorded and never handed over; without a running
//! gateway the batch is not confirmed; settings are checked before anything is opened.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::adapter_write::InboxCommand;
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, LogKind};
use kyubi_credentials::CredentialValues;
use kyubi_rules_contract::rules::{self as r, RulesRecord};
use kyubi_sink_process::server::Backend as _;
use native_write_suggest::Native;
use std::path::{Path, PathBuf};

const NOW: i64 = 1_800_000_000_000;
const POLICY: &str = "5eed000000000000000000000000000000000000000000000000000000000001";

fn log() -> LogId {
    LogId {
        edge: EdgeId::new("edge-a").unwrap(),
        kind: LogKind::Rules,
    }
}

fn action(
    id: u8,
    operation: &str,
    parameters: serde_json::Value,
    valid_until_wall: i64,
) -> RulesRecord {
    RulesRecord::ActionRequest(r::ActionRequest {
        action_id: Hash32::from_bytes([id; 32]),
        site: r::SiteId::new("edge-a").unwrap(),
        incident_key: Hash32::from_bytes([9; 32]),
        action: "share load".into(),
        step: 0,
        of_action: None,
        principal: "rule main-low v2".into(),
        policy: Hash32::from_bytes([1; 32]),
        target_scope: "edge-a".into(),
        target_instance: String::new(),
        target_entity_kind: String::new(),
        target_external_id: None,
        expected_revision: None,
        operation: operation.into(),
        parameters: r::Bytes(serde_json::to_vec(&parameters).unwrap()),
        valid_until_event: valid_until_wall,
        valid_until_wall,
    })
}

fn suggest(id: u8, value: i64, valid_until_wall: i64) -> RulesRecord {
    action(
        id,
        native_write_suggest::OPERATION,
        serde_json::json!({"point": "speed-sp", "value": value, "reason": "share the load"}),
        valid_until_wall,
    )
}

fn retraction(id: u8) -> RulesRecord {
    RulesRecord::ActionRetraction(r::ActionRetraction {
        action_id: Hash32::from_bytes([id; 32]),
        reason: "the incident was reversed".into(),
        result_key: Hash32::from_bytes([3; 32]),
    })
}

fn sealed(records: Vec<RulesRecord>) -> Vec<Envelope> {
    let mut chain = Chain::new(log());
    records
        .into_iter()
        .map(|rec| chain.append(rec.into_record().unwrap()).unwrap())
        .collect()
}

fn settings(values: &[(&str, &str)]) -> SetupDraft {
    let mut draft = native_write_suggest::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    for (k, v) in values {
        draft.values.insert((*k).into(), (*v).into());
    }
    draft
}

struct GatewayBox {
    _dir: tempfile::TempDir,
    inbox: PathBuf,
    policy: PathBuf,
    data: PathBuf,
}

fn gateway_box() -> GatewayBox {
    let dir = tempfile::tempdir().unwrap();
    let inbox = dir.path().join("inbox");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&inbox).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let policy = dir.path().join("current");
    std::fs::write(&policy, POLICY).unwrap();
    GatewayBox {
        inbox,
        policy,
        data,
        _dir: dir,
    }
}

async fn opened(b: &GatewayBox) -> Native {
    let mut native = Native::at(b.data.clone(), || NOW);
    native
        .open(
            log(),
            settings(&[
                ("inbox", b.inbox.to_str().unwrap()),
                ("policy_file", b.policy.to_str().unwrap()),
            ]),
            vec![],
            CredentialValues::default(),
        )
        .await
        .unwrap();
    native
}

fn left(inbox: &Path) -> Vec<InboxCommand> {
    let mut names: Vec<_> = std::fs::read_dir(inbox)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap())
        .collect()
}

#[tokio::test]
async fn each_suggestion_is_one_request_asked_by_the_rule_even_when_delivered_again() {
    let b = gateway_box();
    let mut native = opened(&b).await;
    let batch = sealed(vec![suggest(1, 46, NOW + 60_000)]);
    native.deliver(batch.clone()).await.unwrap();
    native.deliver(batch.clone()).await.unwrap();
    native.close().await.unwrap();
    // After a restart the same batch again: still one request.
    let mut native = opened(&b).await;
    native.deliver(batch).await.unwrap();
    let commands = left(&b.inbox);
    assert_eq!(commands.len(), 1);
    let c = &commands[0];
    assert_eq!(
        (c.actor.as_str(), c.action.as_str()),
        ("rule-main-low", "request")
    );
    assert_eq!(c.body["target"], "speed-sp");
    assert_eq!(c.body["value"], 46);
    assert_eq!(c.body["policy_digest"], POLICY);
    assert_eq!(c.body["reason"], "share the load");
    assert_eq!(c.body["replace"], false);
    // Its life is the action's own when shorter than the setting.
    assert_eq!(c.body["expires_at_ms"], NOW + 60_000);
    assert_eq!(c.body["issued_at_ms"], NOW);
    assert_eq!(
        c.body["id"].as_str().unwrap(),
        format!("r{}", "01".repeat(20))
    );
}

#[tokio::test]
async fn retracted_expired_unusable_and_other_actions_are_never_handed_over() {
    let b = gateway_box();
    let mut native = opened(&b).await;
    native
        .deliver(sealed(vec![
            retraction(2),
            suggest(2, 40, NOW + 60_000),
            suggest(3, 40, NOW - 1),
            action(
                4,
                native_write_suggest::OPERATION,
                serde_json::json!({"value": 1}),
                NOW + 60_000,
            ),
            action(
                5,
                "notify",
                serde_json::json!({"target": "x", "text": "y"}),
                NOW + 60_000,
            ),
        ]))
        .await
        .unwrap();
    assert!(left(&b.inbox).is_empty());
    // A long-lived action is held to the setting's lifetime.
    native
        .deliver(sealed(vec![suggest(6, 41, NOW + 86_400_000)]))
        .await
        .unwrap();
    let commands = left(&b.inbox);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].body["expires_at_ms"], NOW + 600_000);
}

#[tokio::test]
async fn without_a_running_gateway_the_batch_is_not_confirmed() {
    let b = gateway_box();
    let mut native = opened(&b).await;
    std::fs::remove_file(&b.policy).unwrap();
    assert!(
        native
            .deliver(sealed(vec![suggest(7, 40, NOW + 60_000)]))
            .await
            .is_err()
    );
    assert!(left(&b.inbox).is_empty());
    // Once the gateway runs again, the same action is handed over.
    std::fs::write(&b.policy, POLICY).unwrap();
    native
        .deliver(sealed(vec![suggest(7, 40, NOW + 60_000)]))
        .await
        .unwrap();
    assert_eq!(left(&b.inbox).len(), 1);
}

#[tokio::test]
async fn settings_are_checked_before_anything_is_opened() {
    let b = gateway_box();
    let policy = b.policy.to_str().unwrap();
    let inbox = b.inbox.to_str().unwrap();
    for values in [
        vec![("inbox", "relative/inbox"), ("policy_file", policy)],
        vec![("inbox", inbox), ("policy_file", "current")],
        vec![
            ("inbox", inbox),
            ("policy_file", policy),
            ("lifetime_ms", "0"),
        ],
        vec![("inbox", "/no/such/inbox"), ("policy_file", policy)],
    ] {
        let mut native = Native::at(b.data.clone(), || NOW);
        assert!(
            native
                .open(
                    log(),
                    settings(&values),
                    vec![],
                    CredentialValues::default()
                )
                .await
                .is_err(),
            "{values:?}"
        );
    }
}

#[test]
fn the_manifest_declares_the_rules_capability() {
    let manifest = native_write_suggest::manifest("p".into(), "0".repeat(64), 1).unwrap();
    assert!(
        manifest
            .sink
            .unwrap()
            .capabilities
            .contains(&kyubi_adapter_contract::adapter_sink::Capability::Rules)
    );
}

#[tokio::test]
async fn a_work_order_suggestion_is_one_request_with_its_fields_and_no_value() {
    let b = gateway_box();
    let mut native = opened(&b).await;
    let order = |id: u8, parameters: serde_json::Value| {
        action(
            id,
            native_write_suggest::WORK_ORDER,
            parameters,
            NOW + 60_000,
        )
    };
    native
        .deliver(sealed(vec![
            order(
                6,
                serde_json::json!({"point": "work-order", "reason": "vibration high",
                    "fields": {"asset": 101, "description": "inspect bearing"}}),
            ),
            // No fields, a value instead, or fields that are not an object: unusable.
            order(7, serde_json::json!({"point": "work-order"})),
            order(
                8,
                serde_json::json!({"point": "work-order", "value": 1, "fields": {}}),
            ),
            order(9, serde_json::json!({"point": "work-order", "fields": [1]})),
        ]))
        .await
        .unwrap();
    let commands = left(&b.inbox);
    assert_eq!(commands.len(), 1);
    let c = &commands[0];
    assert_eq!(c.body["target"], "work-order");
    assert_eq!(
        c.body["parameters"],
        serde_json::json!({"asset": 101, "description": "inspect bearing"})
    );
    assert!(c.body.get("value").is_none());
    assert_eq!(c.body["reason"], "vibration high");
    assert_eq!(c.actor, "rule-main-low");
}
