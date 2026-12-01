//! The installed declaration path must use reviewed data, including indirect constants.
#![allow(clippy::unwrap_used)]
use kyubi_config::packages::qualification::{install_candidate, native_candidate_with_data};
#[test]
fn installed_channel_declaration_uses_the_reviewed_document() {
    let temp = tempfile::tempdir().unwrap();
    let candidate = temp.path().join("candidate");
    let document = include_str!("../../src/opcua/source-setup.toml")
        .replace("OPC UA source read settings", "Site channel options");
    native_candidate_with_data(
        &candidate,
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-opcua-adapter")),
        kyubi_connectors::opcua::package::manifest,
        &[("source-setup.toml", &document)],
    )
    .unwrap();
    let fixture = install_candidate(&temp.path().join("state"), &candidate).unwrap();
    let file = fixture
        .package
        .manifest
        .files
        .iter()
        .find(|f| f.path == fixture.package.manifest.entry.artifact())
        .unwrap();
    let output = std::process::Command::new(&fixture.artifact)
        .envs(
            kyubi_config::installed_sources::data_environment(&fixture.package, &fixture.artifact)
                .unwrap(),
        )
        .args([
            "--package-manifest",
            &file.path,
            &file.sha256,
            &file.bytes.to_string(),
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let emitted: kyubi_adapter_contract::adapter::AdapterManifest =
        toml::from_str(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    assert_eq!(emitted.channel_setup.unwrap().label, "Site channel options");
}
