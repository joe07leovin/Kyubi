//! Every shipped package's saved connection loads after the upgrade that renamed its settings:
//! read from every versions declaration under `connectors/` (a package added there is checked
//! with no change here), a connection saved under the old names carries, by the contract's
//! renames and the package's own `carries`, into settings this version's set-up admits.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::{
    adapter_versions::{Compatibility, FORMAT},
    connection_setup::{SetupAdapter, SetupDraft},
};
use std::path::Path;

/// Every versions declaration shipped under `connectors/`, by file.
fn declarations() -> Vec<(String, Compatibility)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors");
    let mut out = Vec::new();
    for package in std::fs::read_dir(&root).unwrap() {
        let package = package.unwrap().path();
        if !package.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(&package).unwrap() {
            let file = file.unwrap().path();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let text = || std::fs::read_to_string(&file).unwrap();
            let declared: Option<Compatibility> = if name.ends_with("versions.toml") {
                Some(toml::from_str(&text()).unwrap())
            } else if name.ends_with("versions.json") {
                Some(serde_json::from_str(&text()).unwrap())
            } else if name == "profile.toml" {
                toml::from_str::<toml::Table>(&text())
                    .unwrap()
                    .remove("compatibility")
                    .map(|c| c.try_into().unwrap())
            } else {
                None
            };
            if let Some(declared) = declared {
                out.push((file.display().to_string(), declared));
            }
        }
    }
    out
}

/// The connection an earlier version saved for each value it took: the format under its old
/// name (each value the package maps itself, else each shape it serves), and every setting the
/// package dropped. With the level and shape it carries onto.
fn saved(declared: &Compatibility) -> Vec<(SetupDraft, String)> {
    let own = declared
        .carries
        .iter()
        .find(|c| c.setting == "payload_shape" && !c.values.is_empty());
    let values: Vec<(String, String)> = match own {
        Some(carry) => carry
            .values
            .iter()
            .map(|(old, new)| (old.clone(), new.clone()))
            .collect(),
        None => declared
            .formats()
            .into_iter()
            .map(|s| (s.clone(), s))
            .collect(),
    };
    values
        .into_iter()
        .map(|(old, new)| {
            let level = declared
                .serves
                .iter()
                .find(|s| s.shape == new)
                .unwrap()
                .level
                .clone();
            let mut values = std::collections::BTreeMap::from([
                ("protocol_level".to_owned(), level),
                ("payload_shape".to_owned(), old),
            ]);
            for dropped in declared.carries.iter().filter(|c| c.to.is_none()) {
                values.insert(dropped.setting.clone(), "saved".into());
            }
            (
                SetupDraft {
                    adapter: "package".into(),
                    values,
                },
                new,
            )
        })
        .collect()
}

#[test]
fn every_packages_saved_connection_loads_after_the_upgrade() {
    let declarations = declarations();
    let serving: Vec<_> = declarations
        .iter()
        .filter(|(_, d)| !d.serves.is_empty())
        .collect();
    // The plant's MQTT output and the SQL outputs are among them (not a vacuous walk).
    for package in [
        "native-mqtt",
        "native-postgres",
        "native-kafka",
        "native-webhook",
    ] {
        assert!(
            serving.iter().any(|(file, _)| file.contains(package)),
            "{package} declares what it serves"
        );
    }
    for (file, declared) in serving {
        let setup = declared.setup(SetupAdapter {
            device_identity: vec![],
            id: "package".into(),
            label: "Package".into(),
            description: "Package".into(),
            fields: vec![],
            actions: vec![],
        });
        let cases = saved(declared);
        assert!(!cases.is_empty(), "{file}");
        for (saved, shape) in cases {
            assert!(
                setup.validate_draft_details(&saved).is_err(),
                "{file}: as saved it does not load"
            );
            let (carried, said) = declared
                .carry(&setup, &saved)
                .unwrap_or_else(|why| panic!("{file}: {why}"))
                .unwrap_or_else(|| panic!("{file}: nothing carried"));
            setup
                .validate_draft_details(&carried)
                .unwrap_or_else(|why| panic!("{file}: {why:?} ({said:?})"));
            declared.check_selection(&carried).unwrap();
            assert_eq!(carried.values[FORMAT], shape, "{file}");
            assert_eq!(
                declared.carry(&setup, &carried).unwrap(),
                None,
                "{file}: carried once"
            );
        }
    }
}
