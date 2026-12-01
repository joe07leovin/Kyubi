//! The package's setup form and policy are reviewed run-time documents: a
//! replacement installed through the shared review path is used without a
//! rebuild, and a malformed one is refused with its cause, never defaulted.
#![allow(clippy::unwrap_used)]
use kyubi_config::packages::qualification::{InstalledFixture, install_candidate};
use std::process::{Command, Output};

fn installed(temp: &std::path::Path, documents: &[(&str, &str)]) -> InstalledFixture {
    let candidate = temp.join("candidate");
    kyubi_config::packages::qualification::native_candidate_with_data(
        &candidate,
        std::path::Path::new(env!("CARGO_BIN_EXE_native-http-json")),
        native_http_json::manifest,
        documents,
    )
    .unwrap();
    install_candidate(&temp.join("state"), &candidate).unwrap()
}

fn run(fixture: &InstalledFixture, args: &[&str]) -> Output {
    Command::new(&fixture.artifact)
        .envs(
            kyubi_config::installed_sources::data_environment(&fixture.package, &fixture.artifact)
                .unwrap(),
        )
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn replaced_setup_form_is_used_without_a_rebuild() {
    let temp = tempfile::tempdir().unwrap();
    let setup = include_str!("../../../../connectors/native-http-json/setup.toml").replacen(
        "HTTP JSON business records",
        "Site record lists",
        1,
    );
    let fixture = installed(temp.path(), &[("setup.toml", &setup)]);
    let file = fixture
        .package
        .manifest
        .files
        .iter()
        .find(|f| f.path == fixture.package.manifest.entry.artifact())
        .unwrap();
    let output = run(
        &fixture,
        &[
            "--package-manifest",
            &file.path,
            &file.sha256,
            &file.bytes.to_string(),
        ],
    );
    assert!(output.status.success());
    let emitted: kyubi_adapter_contract::adapter::AdapterManifest =
        toml::from_str(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    assert!(emitted.setup.label.starts_with("Site record lists"));
}

#[test]
fn malformed_policy_is_refused_with_its_cause() {
    let temp = tempfile::tempdir().unwrap();
    let policy = include_str!("../../../../connectors/native-http-json/policy.toml").replacen(
        "runtime_threads = 2",
        "runtime_threads = \"two\"",
        1,
    );
    assert!(policy.contains("\"two\""));
    let fixture = installed(temp.path(), &[("policy.toml", &policy)]);
    let settings = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../connectors/native-rest-business/settings.json"
    );
    let output = run(&fixture, &["--plan", settings]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("Package data policy.toml"), "{error}");
}
