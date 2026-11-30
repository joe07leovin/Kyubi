//! Hole 57: the disk settings fail closed. They are exactly what the program reads (no setting
//! that nothing reads), a settings store is read as it is written with no value filled in, and
//! the probe backoff and the set-aside bound are refused outside their limits.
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

/// The probe backoff's maximum is at least the measuring interval and within the timer
/// ceiling; the set-aside bound within the capacity ceiling.
#[test]
fn the_backoff_and_set_aside_bounds_are_refused_outside_their_limits() {
    let shipped = kyubi_config::bootstrap_policy().unwrap();
    shipped.validate().unwrap();
    let mut short = shipped;
    short.disk.backoff_max_ms = (short.disk.check_ms.get() - 1).try_into().unwrap();
    assert!(short.validate().is_err(), "a backoff below check_ms");
    let mut long = shipped;
    long.disk.backoff_max_ms = (long.admission.max_timer_ms.get() + 1).try_into().unwrap();
    assert!(long.validate().is_err(), "a backoff past the timer ceiling");
    let mut wide = shipped;
    wide.disk.set_aside_channels = (wide.admission.max_capacity.get() + 1).try_into().unwrap();
    assert!(
        wide.validate().is_err(),
        "a set-aside bound past the capacity ceiling"
    );
    let mut at = shipped;
    at.disk.backoff_max_ms = at.disk.check_ms;
    at.disk.set_aside_channels = at.admission.max_capacity;
    at.validate().unwrap();
}
