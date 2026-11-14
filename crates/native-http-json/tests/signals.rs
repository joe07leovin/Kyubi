//! Actual native process restart and source contract probe; no WAL requirement.
#![allow(clippy::unwrap_used)]
#[test]
fn native_process_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    {
        let case = "native-rest-in";
        let output = std::process::Command::new(
            std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
        )
        .current_dir(&root)
        .arg(root.join("crates/kyubi-source-process/tests/source_probe.py"))
        .arg(root.join("connectors/native-rest-in/smoke.toml"))
        .arg("--case")
        .arg(case)
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_native-http-json"))
        .output()
        .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("PASS:"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_process::conformance::qualify_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-http-json")),
        native_http_json::signals::manifest,
        &root.join("connectors/native-rest-in/smoke.toml"),
        "native-rest-in",
    )
    .await;
}

#[test]
fn a_new_signal_profile_is_captured_as_data_without_a_new_binary() {
    use sha2::{Digest, Sha256};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut profile: toml::Value = toml::from_str(
        &std::fs::read_to_string(root.join("connectors/native-rest-in/profile.toml")).unwrap(),
    )
    .unwrap();
    let setup = profile["setup"]
        .as_str()
        .unwrap()
        .replace("id = \"native-rest-in\"", "id = \"site-json\"");
    profile["setup"] = toml::Value::String(setup);
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("selected.toml");
    std::fs::write(&source, toml::to_string(&profile).unwrap()).unwrap();
    let executable = std::path::Path::new(env!("CARGO_BIN_EXE_native-http-json"));
    let bytes = std::fs::read(executable).unwrap();
    let hash = kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string();
    let bundle = directory.path().join("bundle");
    let output = std::process::Command::new(executable)
        .arg("--signals")
        .arg("--profile")
        .arg(&source)
        .arg("--package")
        .arg(&bundle)
        .arg(executable.file_name().unwrap())
        .arg(hash)
        .arg(bytes.len().to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest: kyubi_core::adapter::AdapterManifest =
        toml::from_str(&std::fs::read_to_string(bundle.join("adapter.toml")).unwrap()).unwrap();
    assert_eq!(manifest.setup.id, "site-json");
    assert_eq!(manifest.files.len(), 2);
    let captured = std::fs::read(bundle.join("profile.toml")).unwrap();
    assert_eq!(captured, std::fs::read(&source).unwrap());
    assert_eq!(
        manifest.files[1].sha256,
        kyubi_core::Hash32::from_bytes(Sha256::digest(&captured).into()).to_string()
    );
    let installed = kyubi_config::packages::qualification::install_candidate(
        &directory.path().join("installed-state"),
        &bundle,
    )
    .unwrap();
    assert_eq!(installed.package.manifest.setup.id, "site-json");
    assert_eq!(manifest.data["profile.toml"], "profile.toml");
    let environment =
        kyubi_config::installed_sources::data_environment(&installed.package, &installed.artifact)
            .unwrap();
    let kyubi_core::adapter::EntryPoint::Native { arguments, .. } = &manifest.entry else {
        panic!("native entry expected")
    };
    let arguments: Vec<String> = arguments
        .iter()
        .map(|a| match a.as_str() {
            "{request_bytes}" | "{response_bytes}" => "1048576".into(),
            "{json_depth}" => "32".into(),
            _ => a.clone(),
        })
        .collect();
    let exchange = || {
        use std::io::Write;
        let mut child = std::process::Command::new(&installed.artifact)
            .args(&arguments)
            .envs(&environment)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(b"{\"version\":4,\"request_id\":1,\"operation\":{\"kind\":\"describe\"}}\n{\"version\":4,\"request_id\":2,\"operation\":{\"kind\":\"close\"}}\n");
        child.wait_with_output().unwrap()
    };
    let output = exchange();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reply: serde_json::Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(reply["result"]["id"], "site-json");
    let reviewed_profile = installed.artifact.parent().unwrap().join("profile.toml");
    std::fs::write(&reviewed_profile, "changed after review").unwrap();
    assert!(
        !exchange().status.success(),
        "tampered reviewed runtime data must fail closed"
    );
    std::fs::write(reviewed_profile, &captured).unwrap();

    std::fs::write(source, "changed after packaging").unwrap();
    assert_eq!(
        std::fs::read(bundle.join("profile.toml")).unwrap(),
        captured
    );
}
