//! Whether the plant model's own tables are kept beside the format's rows is a choice in set-up
//! (owner 2026-11-25, milestone 2): every SQL package offers the same two, and each one it offers
//! loads. "tables" brings the plant model: one table per kind of entity beside the readings, and a current table
//! per entity with real references (the merged relationships and sql-current code).
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_sql_sink::layout::Layout;
use std::path::Path;

#[test]
fn every_offered_layout_loads_and_context_brings_the_plant_model() {
    let connectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors");
    let mut packages = 0;
    let setting = kyubi_sql_sink::layout::model_setting().unwrap();
    for package in ["native-postgres", "native-mysql", "native-sqlserver"] {
        let text = std::fs::read_to_string(connectors.join(package).join("setup.toml")).unwrap();
        let setup: toml::Table = toml::from_str(&text).unwrap();
        let field = setup["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"].as_str() == Some(setting.as_str()))
            .unwrap_or_else(|| panic!("{package}: no {setting} field"));
        // Shown in set-up, not under "more settings", as a choice of what is written.
        assert_eq!(field["essential"].as_bool(), Some(true), "{package}");
        assert_eq!(field["kind"]["type"].as_str(), Some("choice"), "{package}");
        let offered: Vec<&str> = field["kind"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["value"].as_str().unwrap())
            .collect();
        assert_eq!(offered, ["none", "tables"], "{package}");
        for value in offered {
            let draft = SetupDraft {
                adapter: package.into(),
                values: [(setting.clone(), value.to_owned())].into(),
            };
            let layout =
                Layout::selected(&draft).unwrap_or_else(|e| panic!("{package} {value}: {e:?}"));
            if value == "tables" {
                assert!(!layout.context.is_empty(), "{package}: entity tables");
                assert!(
                    layout.derive.as_ref().is_some_and(|d| d.current.is_some()),
                    "{package}: current tables with references"
                );
            } else {
                assert!(
                    layout.context.is_empty(),
                    "{package}: the format's rows only"
                );
            }
        }
        packages += 1;
    }
    assert_eq!(packages, 3);
}
