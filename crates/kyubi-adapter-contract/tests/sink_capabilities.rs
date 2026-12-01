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
    assert!(sink.capabilities.iter().any(Capability::is_unknown));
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
    assert!(!sink.capabilities.iter().any(Capability::is_unknown));
}

/// A manifest read and written again keeps the name of a capability this host does not know, so
/// a newer host's declaration is not lost by an older one that re-writes it.
#[test]
fn an_unknown_capability_name_survives_being_written_again() {
    let sink = declared(&["validate", "deliver", "a_future_capability", "another_one"]);
    let written = serde_json::to_value(&sink).unwrap();
    let mut names: Vec<&str> = written["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["a_future_capability", "another_one", "deliver", "validate"]
    );
    let again: Declaration = serde_json::from_value(written).unwrap();
    assert_eq!(again, sink);
    assert!(
        again
            .capabilities
            .contains(&Capability::Unknown("a_future_capability".into()))
    );
}

/// Every known capability is written as the name it was read from.
#[test]
fn a_known_capability_round_trips_by_its_name() {
    for name in [
        "validate", "deliver", "context", "rules", "window", "describe", "arrived", "mapped",
        "preview", "hold",
    ] {
        let capability: Capability = serde_json::from_value(serde_json::json!(name)).unwrap();
        assert!(!capability.is_unknown(), "{name}");
        assert_eq!(serde_json::to_value(&capability).unwrap(), name);
    }
}
