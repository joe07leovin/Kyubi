//! The planner's defaults and the host's planning settings come from one asset (moved from the
//! configuration repository's tests with the planner).

#[test]
fn planner_defaults_have_one_asset() {
    let policy = kyubi_config::bootstrap_policy().unwrap();
    assert_eq!(
        kyubi_history::config_of(&policy.planning),
        kyubi_history_contract::BackfillConfig::default()
    );
}
