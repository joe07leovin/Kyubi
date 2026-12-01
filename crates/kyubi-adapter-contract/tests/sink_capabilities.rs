//! A host older than its package keeps a capability name it does not know and ignores it, so the
//! package still loads (without what the host cannot use).
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_sink::{Capability, Declaration};

fn declared(names: &[&str]) -> Declaration {
    let policy: serde_json::Value =
        toml::from_str(include_str!("../../../config/sink-process-defaults.toml")).unwrap();
    serde_json::from_value(serde_json::json!({
        "capabilities": names,
        "policy": policy,
    }))
    .unwrap()
}

#[test]
fn an_unknown_capability_name_is_accepted_and_ignored() {
    let sink = declared(&["validate", "deliver", "hold", "a_future_capability"]);
    sink.validate().unwrap();
    assert!(sink.capabilities.contains(&Capability::Hold));
    assert!(sink.capabilities.contains(&Capability::Unknown));
    assert!(!sink.capabilities.contains(&Capability::Rules));
}

#[test]
fn an_unknown_capability_never_stands_in_for_a_required_one() {
    let sink = declared(&["validate", "a_future_capability"]);
    assert!(sink.validate().is_err());
}

#[test]
fn known_names_still_parse_to_their_own_capability() {
    let sink = declared(&["validate", "deliver"]);
    assert!(!sink.capabilities.contains(&Capability::Unknown));
}
