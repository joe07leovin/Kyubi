//! Normal CLI entry points reject contradictions rather than silently falling back.
#![allow(clippy::unwrap_used)]
use std::{path::Path, process::Command};
fn invoke(config: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .current_dir(config.parent().unwrap())
        .args([
            "--config",
            config.to_str().unwrap(),
            "ontology",
            "show",
            "--json",
        ])
        .output()
        .unwrap()
}
#[test]
fn selected_company_hint_and_contradiction_go_through_configuration_admission() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let packs = temp.path().join("dictionary");
    std::fs::create_dir_all(packs.join("languages")).unwrap();
    std::fs::copy(
        root.join("context/dictionary/languages/en.toml"),
        packs.join("languages/en.toml"),
    )
    .unwrap();
    std::fs::copy(
        root.join("context/dictionary/ont-001.toml"),
        packs.join("sample.toml"),
    )
    .unwrap();
    std::fs::copy(
        root.join("testdata/dictionary/company-good.toml"),
        packs.join("company.toml"),
    )
    .unwrap();
    let config = temp.path().join("channels.toml");
    std::fs::write(&config,format!("[edge]\nid='fixture'\nstate_dir='{}'\n[dictionary]\ndirectory='{}'\npacks=['ONT-001','company']\n",temp.path().join("state").display(),packs.display())).unwrap();
    let output = invoke(&config);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let tank = value["machine_types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|term| term["name"] == "tank")
        .unwrap();
    assert!(
        tank["can_have"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["measure"] == "flow")
    );
    std::fs::copy(
        root.join("testdata/dictionary/company-bad.toml"),
        packs.join("company.toml"),
    )
    .unwrap();
    let output = invoke(&config);
    assert!(!output.status.success());
    let cause = String::from_utf8_lossy(&output.stderr);
    for expected in [
        "sample.toml",
        "company.toml",
        "tank must have level",
        "tank must not have level",
    ] {
        assert!(cause.contains(expected), "{cause}");
    }
    assert!(
        !temp.path().join("state").exists(),
        "read-only reference command must not create runtime state"
    );
}
#[test]
fn no_dictionary_selection_has_an_empty_reference() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("channels.toml");
    std::fs::write(&config, "[edge]\nid='fixture'\n").unwrap();
    let output = invoke(&config);
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(value["machine_types"].as_array().unwrap().is_empty());
}
