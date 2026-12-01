//! Native operator flow: select an arbitrary schema, check and apply its CSV, inspect its model.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_context::{
    RawMappingRow,
    schema_pack::{Catalog, Engine, Selection},
};
use std::{path::Path, process::Command};
#[path = "../../../kyubi-base/tests/fixtures/demo_plant.rs"]
mod demo;
fn command(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .current_dir(root)
        .arg("--config")
        .arg(root.join("channels.toml"))
        .args(args)
        .output()
        .unwrap()
}
fn success(root: &Path, args: &[&str]) -> String {
    let out = command(root, args);
    assert!(
        out.status.success(),
        "{args:?}: {} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
#[test]
fn company_pack_and_no_pack_work_through_native_mapping_commands() {
    for structured in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../");
        let mut config = format!(
            "[edge]\nid='context-test'\nstate_dir={:?}\nlog_dir={:?}\n",
            root.join("state"),
            root.join("raw")
        );
        let engine = if structured {
            let packs = root.join("packs");
            std::fs::create_dir(&packs).unwrap();
            std::fs::copy(
                source.join("context/schema/common.toml"),
                packs.join("common.toml"),
            )
            .unwrap();
            std::fs::copy(
                source.join("testdata/context-010/company-schema.toml"),
                packs.join("company.toml"),
            )
            .unwrap();
            config += "[context]\ndirectory='packs'\npacks=['company']\n";
            Catalog::load(&packs, std::num::NonZeroUsize::new(1000000).unwrap())
                .unwrap()
                .select(&Selection {
                    packs: vec!["company".into()],
                    ..Default::default()
                })
                .unwrap()
        } else {
            Engine::empty(std::num::NonZeroUsize::new(1000000).unwrap())
        };
        std::fs::write(root.join("channels.toml"), config).unwrap();
        let (discovered, _) = demo::browse().unwrap();
        let mut row = RawMappingRow {
            device: demo::DEVICE.into(),
            address: discovered.variables[0].node.clone(),
            status: "confirmed".into(),
            ..Default::default()
        };
        for (field, value) in [
            ("plant", "north"),
            ("building", "production"),
            ("line", "mixing"),
            ("cell", "reactor"),
            ("station", "temperature"),
        ] {
            if structured {
                row.set_cell(field, value.into());
            }
        }
        let schema = engine.mapping_schema().unwrap();
        let workbook = kyubi_mapping_xlsx::write_xlsx_with(
            &schema,
            std::slice::from_ref(&row),
            &Default::default(),
        )
        .unwrap();
        let roundtrip = kyubi_mapping_xlsx::read_workbook(&schema, &workbook)
            .unwrap()
            .rows;
        assert_eq!(roundtrip[0].address, row.address);
        for level in engine.pack.levels.as_deref().unwrap_or_default() {
            assert_eq!(roundtrip[0].cell(&level.id), row.cell(&level.id));
        }
        std::fs::write(
            root.join("candidate.csv"),
            kyubi_mapping_csv::write_mapping_with(&schema, &roundtrip).unwrap(),
        )
        .unwrap();
        success(root, &["mapping", "check", "candidate.csv", "--demo-plant"]);
        success(
            root,
            &[
                "mapping",
                "import",
                "candidate.csv",
                "--demo-plant",
                "--yes",
                "--by",
                "fixture-engineer",
            ],
        );
        assert!(
            root.join("state/mapping.csv.bundles/current").is_file(),
            "import must activate a new bundle, not adopt an input as legacy state"
        );
        let model = success(root, &["model", "show", "--json"]);
        if structured {
            assert!(
                model.contains("plant north") && model.contains("station temperature"),
                "{model}"
            );
        } else {
            assert!(model.contains(&row.address), "{model}");
        }
        // No collector ran in this fixture: missing evidence must remain unavailable.
        let missing = command(root, &["status"]);
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr).contains("operations unavailable"));
        // Exercise the actual CLI against a stopped cache, without claiming a live connection.
        let cache = serde_json::json!({"version":1,"instance":1,"at_ms":0,"phase":"stopped","sealed_values":0,"sealed_payload_bytes":0,"sealed_gaps":0,"append_failures":0,"append_us":null,"worst_append_us":null,"raw_head":null,"values_rate":null,"payload_rate":null,"storage":null,"decision":null,"sources":[],"faces":[]});
        std::fs::write(
            root.join("state/operations.json"),
            serde_json::to_vec(&cache).unwrap(),
        )
        .unwrap();
        let status = success(root, &["status", "--json"]);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&status).unwrap()["phase"],
            "stopped"
        );
    }
}
