//! Which setup fields a person sees first (owner-approved docs/designs/source-connect.html,
//! 2026-11-24): every shipped package says so for every field, and at least one field is shown.
//! Where a package does not say, the rule is "required with no default".
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::connection_setup::SetupAdapter;
use std::path::{Path, PathBuf};

fn setup_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            setup_files(&path, out);
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("setup.toml"))
        {
            out.push(path);
        }
    }
}

#[test]
fn every_shipped_package_marks_each_field_and_shows_at_least_one_first() {
    let mut files = Vec::new();
    setup_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors"),
        &mut files,
    );
    assert!(files.len() >= 30, "{files:?}");
    for path in files {
        let setup: SetupAdapter = toml::from_str(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let unmarked: Vec<_> = setup
            .fields
            .iter()
            .filter(|f| f.essential.is_none())
            .map(|f| f.id.clone())
            .collect();
        assert!(
            unmarked.is_empty(),
            "{}: unmarked {unmarked:?}",
            path.display()
        );
        assert!(
            setup.fields.is_empty() || setup.fields.iter().any(|f| f.is_essential()),
            "{}: nothing is shown first",
            path.display()
        );
    }
}

#[test]
fn an_unmarked_field_is_shown_first_only_when_a_person_must_give_it() {
    let mut setup: SetupAdapter = toml::from_str(
        r#"
id = "fixture"
label = "Fixture"
description = "a fixture"
actions = []
[[fields]]
id = "host"
label = "Host"
help = "where"
required = true
max_bytes = 64
[[fields]]
id = "port"
label = "Port"
help = "which"
required = true
max_bytes = 8
default = "1883"
[[fields]]
id = "note"
label = "Note"
help = "anything"
required = false
max_bytes = 64
[[fields]]
id = "qos"
label = "QoS"
help = "tuning"
required = true
max_bytes = 1
essential = false
"#,
    )
    .unwrap();
    let shown = |s: &SetupAdapter| -> Vec<(String, bool)> {
        s.fields
            .iter()
            .map(|f| (f.id.clone(), f.is_essential()))
            .collect()
    };
    let expected = vec![
        ("host".to_owned(), true),
        ("port".to_owned(), false),
        ("note".to_owned(), false),
        ("qos".to_owned(), false),
    ];
    assert_eq!(shown(&setup), expected);
    // The screens get every field settled, the rule applied once.
    setup = setup.with_essentials();
    assert!(setup.fields.iter().all(|f| f.essential.is_some()));
    assert_eq!(shown(&setup), expected);
}
