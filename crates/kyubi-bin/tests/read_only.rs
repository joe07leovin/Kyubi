//! Read-only commands never write (C09): the folder tree is the same, byte for byte, before and
//! after each of them, on a fresh edge and on one still in the legacy layout (state files beside
//! `channels.toml`). Moving the legacy files is the explicit, locked `kyubi state migrate`.

// Test-only file: a failed fixture should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use kyubi_context::mapping_rules::RawMappingRow;

/// Every path under `dir` with its bytes (`None` for a folder).
fn snapshot(dir: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            if path.is_dir() {
                out.insert(name, None);
                walk(root, &path, out);
            } else {
                out.insert(name, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Fails naming the paths that were added, removed or changed since `before`.
fn assert_unchanged(dir: &Path, before: &BTreeMap<String, Option<Vec<u8>>>, args: &[&str]) {
    let after = snapshot(dir);
    let mut differ: Vec<&String> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    differ.sort();
    differ.dedup();
    assert!(differ.is_empty(), "{args:?} changed {differ:?}");
}

fn kyubi(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .current_dir(dir)
        .arg("--config")
        .arg(dir.join("cfg/channels.toml"))
        .args(args)
        .output()
        .unwrap()
}

/// An edge whose state folder (`state/`) does not exist yet.
fn edge() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("cfg")).unwrap();
    std::fs::write(
        dir.path().join("cfg/channels.toml"),
        format!(
            "[edge]\nid = \"edge-test\"\nstate_dir = {:?}\nlog_dir = {:?}\n",
            dir.path().join("state").display().to_string(),
            dir.path().join("raw").display().to_string(),
        ),
    )
    .unwrap();
    dir
}

/// The older layout: the mapping, its rules and a proposals file beside `channels.toml`.
fn legacy(dir: &Path) {
    let row = RawMappingRow {
        row: 2,
        device: "d".into(),
        address: "ns=3;s=TK201.Level".into(),
        equipment: "tk-201".into(),
        equipment_class: "tank".into(),
        signal: "level".into(),
        signal_property: "level".into(),
        status: "confirmed".into(),
        ..RawMappingRow::default()
    }
    .with_cells([
        ("site", "pbg".into()),
        ("area", "salts".into()),
        ("unit", "u200".into()),
    ]);
    let csv = kyubi_mapping_csv::write_mapping(&schema_fixture::schema(), &[row]).unwrap();
    std::fs::write(dir.join("cfg/mapping.csv"), csv).unwrap();
    std::fs::write(dir.join("cfg/ontology-proposals.jsonl"), "").unwrap();
}

const READ_ONLY: [&[&str]; 8] = [
    &["model", "show"],
    &["model", "show", "--json"],
    &["ontology", "show"],
    &["ontology", "proposals"],
    &["read", "--last", "5"],
    &["read", "--mapping-history"],
    &["verify"],
    &["mapping", "check", "cfg/mapping.csv"],
];

#[test]
fn read_only_commands_leave_a_fresh_edge_untouched() {
    let dir = edge();
    let before = snapshot(dir.path());
    for args in READ_ONLY {
        kyubi(dir.path(), args);
        assert_unchanged(dir.path(), &before, args);
    }
}

#[test]
fn commands_refuse_the_legacy_layout_and_leave_it_untouched() {
    let dir = edge();
    legacy(dir.path());
    let before = snapshot(dir.path());
    for args in READ_ONLY {
        kyubi(dir.path(), args);
        assert_unchanged(dir.path(), &before, args);
    }
    let shown = kyubi(dir.path(), &["model", "show", "--json"]);
    assert!(!shown.status.success(), "{shown:?}");
    let said = String::from_utf8(shown.stderr).unwrap();
    assert!(
        said.contains("kyubi state migrate"),
        "the legacy mapping is refused with the way out: {said}"
    );
}

#[test]
fn state_migrate_moves_the_legacy_files_once_and_is_explicit() {
    let dir = edge();
    legacy(dir.path());
    let moved = kyubi(dir.path(), &["state", "migrate"]);
    assert!(moved.status.success(), "{moved:?}");
    assert!(dir.path().join("state/mapping.csv").is_file());
    assert!(dir.path().join("state/ontology-proposals.jsonl").is_file());
    assert!(!dir.path().join("cfg/mapping.csv").exists());
    assert!(
        dir.path().join("cfg/channels.toml").is_file(),
        "settings stay"
    );
    let shown = kyubi(dir.path(), &["model", "show", "--json"]);
    assert!(
        String::from_utf8(shown.stdout)
            .unwrap()
            .contains("ns=3;s=TK201.Level")
    );
    // Nothing left to move: the second run changes nothing.
    let before = snapshot(dir.path());
    let again = kyubi(dir.path(), &["state", "migrate"]);
    assert!(again.status.success(), "{again:?}");
    assert_unchanged(dir.path(), &before, &["state", "migrate"]);
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
