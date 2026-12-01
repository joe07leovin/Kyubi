//! Profile and transport regression checks.
use anyhow::Result;
use native_graphql::{Action, Capability, Operation, Subscription, result_data};
use serde_json::{Map, Value, json};

fn sample(key: &str) -> Result<Operation> {
    let profile: Value = serde_json::from_str(include_str!(
        "../../../../connectors/native-graphql/example/profile.json"
    ))?;
    Ok(serde_json::from_value(profile[key].clone())?)
}

#[test]
fn mutations_require_write_capability_and_variables_remain_literal() -> Result<()> {
    let operation = sample("approved_write")?;
    assert!(operation.payload(Capability::Query, Map::new()).is_err());
    let mut vars = Map::new();
    vars.insert("key".into(), json!("\") { malicious } #"));
    let body = operation.payload(Capability::Mutation, vars.clone())?;
    assert_eq!(body["query"], operation.document);
    assert_eq!(body["variables"], json!(vars));
    Ok(())
}

#[test]
fn subscribe_after_ack_and_refuse_partial_or_wrong_operation() -> Result<()> {
    let (mut session, init) = Subscription::start(
        "live".into(),
        &sample("subscription")?,
        Map::new(),
        Map::new(),
    )?;
    assert_eq!(init["type"], "connection_init");
    let next = |id: &str, value| json!({"type":"next","id":id,"payload":{"data":{"value":value}}});
    assert!(session.receive(next("live", 0)).is_err());
    assert!(matches!(
        session.receive(json!({"type":"connection_ack"}))?,
        Action::Send(_)
    ));
    assert!(session.receive(next("other", 0)).is_err());
    for i in 0..10000 {
        assert_eq!(
            session.receive(next("live", i))?,
            Action::Data(json!({"value":i}))
        );
    }
    assert!(result_data(&json!({"data":{"value":0},"errors":[{}]})).is_err());
    Ok(())
}
