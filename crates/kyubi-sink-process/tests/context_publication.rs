//! Layout spelling is independent of confirmed context and transport identity.
#![allow(clippy::unwrap_used)]
use kyubi_sink_process::context_publication::Layout;
#[test]
fn every_asset_has_one_stable_key_and_only_confirmed_rows() {
    let layout = Layout::load("layout.toml").unwrap();
    let rows = kyubi_core::testing::context::evidence();
    let log = kyubi_core::testing::sample_log();
    let messages = layout.messages(&log, &rows[0]).unwrap();
    assert_eq!(messages.len(), 2);
    let values: Vec<serde_json::Value> = messages
        .iter()
        .map(|(_, _, body)| serde_json::from_slice(body).unwrap())
        .collect();
    let asset = values
        .iter()
        .find(|v| v["points"].as_array().unwrap().len() == 1)
        .unwrap();
    assert_eq!(asset["points"][0]["fields"]["measure"], "temperature");
    assert!(asset["points"][0]["fields"]["sort"].is_null());
    let changed = layout.messages(&log, &rows[3]).unwrap();
    assert_eq!(
        messages.iter().map(|m| &m.0).collect::<Vec<_>>(),
        changed.iter().map(|m| &m.0).collect::<Vec<_>>()
    );
    assert!(changed.iter().any(|(_, _, body)| {
        serde_json::from_slice::<serde_json::Value>(body).unwrap()["closed"]
            .as_array()
            .unwrap()
            .len()
            == 1
    }));
    let mut renamed = layout.clone();
    renamed.root = "company/context".into();
    for v in renamed.keys.values_mut() {
        *v = format!("company_{v}");
    }
    renamed.validate().unwrap();
    let changed = renamed.messages(&log, &rows[0]).unwrap();
    assert!(
        changed
            .iter()
            .all(|(_, topic, _)| topic.starts_with("company/context/"))
    );
    assert!(
        serde_json::from_slice::<serde_json::Value>(&changed[0].2)
            .unwrap()
            .get("company_asset")
            .is_some()
    );
}
