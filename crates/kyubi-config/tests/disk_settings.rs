//! Hole 57: the disk settings are exactly what the program reads, and a settings store is
//! read as it is written, with no value filled in for it.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::configuration::ConfigurationPolicy;

fn shipped() -> serde_json::Value {
    serde_json::to_value(kyubi_config::bootstrap_policy().unwrap()).unwrap()
}

/// The log does not retire segments, so a replay-window setting would be read by nothing:
/// there is none, and a store that names one is refused.
#[test]
fn there_is_no_replay_window_setting_and_a_store_naming_one_is_refused() {
    let mut policy = shipped();
    assert!(policy["disk"].get("replay_window_ms").is_none());
    policy["disk"]["replay_window_ms"] = 604_800_000.into();
    assert!(serde_json::from_value::<ConfigurationPolicy>(policy).is_err());
}

/// Missing values fail closed: a store without the disk or the logging settings is refused,
/// never filled in with the shipped values.
#[test]
fn a_store_without_the_disk_or_logging_settings_is_refused() {
    for group in ["disk", "logging"] {
        let mut policy = shipped();
        policy.as_object_mut().unwrap().remove(group).unwrap();
        assert!(
            serde_json::from_value::<ConfigurationPolicy>(policy).is_err(),
            "{group}"
        );
    }
}
