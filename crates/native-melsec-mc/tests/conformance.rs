//! Real bounded process and independent read-only peer.
#![allow(clippy::unwrap_used)]
#[test]
fn native_wire_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(root.join("crates/kyubi-plant-source/tests/probe.py"))
    .arg(root.join("connectors/native-melsec-mc/smoke.toml"))
    .arg("--binary")
    .arg(env!("CARGO_BIN_EXE_native-melsec-mc"))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("PASS:"));
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_conformance::conformance::qualify_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-melsec-mc")),
        native_melsec_mc::manifest,
        &root.join("connectors/native-melsec-mc/smoke.toml"),
        "native-melsec-mc",
    )
    .await;
}

#[test]
fn reviewed_device_table_changes_native_validation_and_tampering_is_refused() {
    use std::io::Write;
    let directory = tempfile::tempdir().unwrap();
    let candidate = directory.path().join("candidate");
    let text = "public_reference = 'https://example.invalid/fixture'\n[device]\nX = {code=156, bit=false, radix=16, maximum=8191}\n";
    kyubi_config::packages::qualification::native_candidate_with_data(
        &candidate,
        std::path::Path::new(env!("CARGO_BIN_EXE_native-melsec-mc")),
        native_melsec_mc::manifest,
        &[("devices.toml", text)],
    )
    .unwrap();
    let installed = kyubi_config::packages::qualification::install_candidate(
        &directory.path().join("state"),
        &candidate,
    )
    .unwrap();
    let environment =
        kyubi_config::installed_sources::data_environment(&installed.package, &installed.artifact)
            .unwrap();
    let mut settings = installed.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("points".into(), "[\"X:1A\"]".into());
    let request = serde_json::json!({"version":3,"request_id":2,"operation":{"kind":"validate","settings":settings}});
    let close = serde_json::json!({"version":3,"request_id":3,"operation":{"kind":"close"}});
    let describe = serde_json::json!({"version":3,"request_id":1,"operation":{"kind":"describe"}});
    let input = format!("{describe}\n{request}\n{close}\n");
    let exchange = || {
        let mut child = std::process::Command::new(&installed.artifact)
            .args([
                "--request-bytes",
                "1048576",
                "--reply-bytes",
                "1048576",
                "--json-depth",
                "32",
            ])
            .envs(&environment)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let reply = serde_json::from_slice::<serde_json::Value>(
            output.stdout.split(|b| *b == b'\n').nth(1).unwrap(),
        )
        .unwrap();
        (output.status.success(), reply)
    };
    let admitted = exchange();
    assert!(admitted.0);
    assert_eq!(admitted.1["result"]["kind"], "validated");
    // Tampering is refused either way: where the verified file is held against writers
    // (Windows) the write itself fails and the reviewed table still validates; elsewhere the
    // changed table is refused at use.
    match std::fs::write(
        installed.artifact.parent().unwrap().join("devices.toml"),
        text.replace("8191", "8190"),
    ) {
        Err(_) => {
            let (ok, unchanged) = exchange();
            assert!(ok);
            assert_eq!(unchanged["result"]["kind"], "validated");
        }
        Ok(()) => {
            let (_, refused) = exchange();
            assert_eq!(refused["result"]["kind"], "failed");
            assert_eq!(refused["result"]["reason"], "configuration");
        }
    }
}
