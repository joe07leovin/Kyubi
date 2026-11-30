//! Error categories and causal chains preserve the existing operator diagnostics.
use std::error::Error;

use kyubi_adapter_contract::{
    adapter_capabilities::{DiscoveryError, DiscoveryHints},
    adapter_versions::{Compatibility, PeerVersion, VersionError, VersionRule},
    fault_control::{FaultControlError, canonical_device_address},
};
use kyubi_core::source_position::{PositionTokenError, validate_token};

#[test]
fn discovery_failure_retains_the_domain_cause_without_changing_the_message() {
    let hints = DiscoveryHints {
        unit: Some(String::new()),
        ..Default::default()
    };
    let error = hints.validate().unwrap_err();
    assert!(matches!(error, DiscoveryError::Unit(_)));
    assert_eq!(error.to_string(), "Invalid discovery unit");
    assert!(
        error
            .source()
            .unwrap()
            .downcast_ref::<kyubi_core::ValueError>()
            .is_some()
    );
}

#[test]
fn address_parse_failure_keeps_its_cause_and_does_not_echo_input() {
    let error = canonical_device_address("http://[private-canary").unwrap_err();
    assert!(matches!(error, FaultControlError::AddressParse(_)));
    assert_eq!(
        error.to_string(),
        "Invalid device address: use a host, IP literal or credential-free URI"
    );
    assert!(
        error
            .source()
            .unwrap()
            .downcast_ref::<url::ParseError>()
            .is_some()
    );
    assert!(!format!("{error:?}").contains("private-canary"));
}

#[test]
fn replay_position_failures_are_distinct_and_keep_the_existing_messages() {
    for (token, message, category) in [
        ("", "source position token is empty", 0),
        (
            "abc",
            "source position token exceeds declared byte budget",
            1,
        ),
        ("\n", "source position token contains control characters", 2),
    ] {
        let error = validate_token(token, 2).unwrap_err();
        assert_eq!(error.to_string(), message);
        assert!(matches!(
            (category, error),
            (0, PositionTokenError::Empty)
                | (1, PositionTokenError::Budget)
                | (2, PositionTokenError::Control)
        ));
    }
}

#[test]
fn unsupported_version_carries_structured_context_and_the_same_diagnostic() {
    let declaration = Compatibility {
        speaks: vec![VersionRule {
            label: "fixture".into(),
            accepted: vec![],
            minimum: Some("1.2".into()),
            maximum: Some("2.0".into()),
        }],
        serves: vec![],
        carries: vec![],
        upgrades_from: vec![],
    };
    let error = declaration
        .check_peer(&[PeerVersion {
            label: "fixture".into(),
            version: Some("3.0".into()),
        }])
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Peer fixture announced 3.0; package accepts from 1.2 through 2.0, inclusive"
    );
    assert!(
        matches!(error, VersionError::UnsupportedPeer { label, version, .. } if label == "fixture" && version == "3.0")
    );
}

#[test]
fn settings_error_keeps_the_cause_but_debug_does_not_print_captured_input() {
    let error = kyubi_adapter_contract::connection_setup::SetupError::Failed {
        message: "Invalid captured configuration".into(),
        source: Box::new(std::io::Error::other("private-input-canary")),
    };
    assert_eq!(error.to_string(), "Invalid captured configuration");
    assert!(!format!("{error:?}").contains("private-input-canary"));
    assert_eq!(error.source().unwrap().to_string(), "private-input-canary");
}
