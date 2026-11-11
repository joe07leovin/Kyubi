//! Naming selection is exercised through the native CLI and a disposable workspace.
#![allow(clippy::unwrap_used)]
use kyubi_context::schema_pack::{Catalog, Selection};
use std::{num::NonZeroUsize, path::Path, process::Command};
#[test]
fn company_and_absent_naming_work_through_native_export() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../");
    for enabled in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("schema")).unwrap();
        std::fs::create_dir(root.join("names")).unwrap();
        std::fs::copy(
            source.join("context/schema/common.toml"),
            root.join("schema/common.toml"),
        )
        .unwrap();
        std::fs::copy(
            source.join("testdata/context-010/company-schema.toml"),
            root.join("schema/company.toml"),
        )
        .unwrap();
        std::fs::write(root.join("names/company.toml"),"id='company'\n[[fields]]\nname='station'\nrecord=true\nrule_kind='Company station'\n[[words]]\nfield='station'\nwords=['spare']\nvalue='company-station'\n").unwrap();
        let schema_path = root.join("schema/company.toml");
        let mut company: toml::Value =
            toml::from_str(&std::fs::read_to_string(&schema_path).unwrap()).unwrap();
        let audit: toml::Value = toml::from_str(
            &std::fs::read_to_string(source.join("context/schema/isa95.toml")).unwrap(),
        )
        .unwrap();
        let columns = company["columns"].as_array_mut().unwrap();
        for (index, name) in ["tag_name", "guessed", "confidence", "confidence_reason"]
            .iter()
            .enumerate()
        {
            let mut column = audit["columns"]
                .as_array()
                .unwrap()
                .iter()
                .find(|column| column["name"].as_str() == Some(name))
                .unwrap()
                .clone();
            column["position"] = toml::Value::Integer((50 + index) as i64);
            column["order"] = toml::Value::Integer((50 + index) as i64);
            column["always_visible"] = toml::Value::Boolean(true);
            column["enabled_for"] = toml::Value::Array(vec![]);
            columns.push(column);
        }
        std::fs::write(schema_path, toml::to_string(&company).unwrap()).unwrap();
        let mut config = format!(
            "[edge]\nid='naming-test'\nstate_dir={:?}\nlog_dir={:?}\n[context]\ndirectory='schema'\npacks=['company']\n",
            root.join("state"),
            root.join("raw")
        );
        if enabled {
            config += "[naming]\ndirectory='names'\npacks=['company']\n";
        }
        std::fs::write(root.join("channels.toml"), config).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kyubi"))
            .current_dir(root)
            .args([
                "--config",
                "channels.toml",
                "mapping",
                "export",
                "--demo-plant",
                "--out",
                "draft.csv",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let engine = Catalog::load(&root.join("schema"), NonZeroUsize::new(1_048_576).unwrap())
            .unwrap()
            .select(&Selection {
                packs: vec!["company".into()],
                ..Default::default()
            })
            .unwrap();
        let rows = kyubi_mapping_csv::read_mapping(
            &engine.mapping_schema().unwrap(),
            &std::fs::read(root.join("draft.csv")).unwrap(),
        )
        .unwrap();
        assert_eq!(rows.len(), 18);
        if enabled {
            let row = rows
                .iter()
                .find(|row| row.tag_name == "Plant_Spare_01")
                .unwrap();
            assert_eq!(row.cell("station"), "company-station");
            assert!(row.is_guess("station"));
        } else {
            assert!(rows.iter().all(|row| row.guessed.is_empty()
                && row.status == "suggested"
                && row.confidence == "Low"));
        }
    }
}
