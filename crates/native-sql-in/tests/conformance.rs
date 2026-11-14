//! Actual native process restart and source contract probe; no WAL requirement.
#![allow(clippy::unwrap_used)]
#[test]
fn native_process_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    {
        let case = "native-sql-in-postgres";
        let output = std::process::Command::new(
            std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
        )
        .current_dir(&root)
        .arg(root.join("crates/kyubi-source-process/tests/source_probe.py"))
        .arg(root.join("connectors/native-sql-in/smoke.toml"))
        .arg("--case")
        .arg(case)
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_native-sql-in"))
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
        std::path::Path::new(env!("CARGO_BIN_EXE_native-sql-in")),
        native_sql_in::manifest,
        &root.join("connectors/native-sql-in/smoke.toml"),
        "native-sql-in-postgres",
    )
    .await;
}

#[test]
fn profile_identity_and_versions_are_captured_without_an_engine_registry() {
    use std::io::Write;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut data: toml::Value = toml::from_str(
        &std::fs::read_to_string(root.join("connectors/native-sql-in/profiles/postgres.toml"))
            .unwrap(),
    )
    .unwrap();
    data["id"] = toml::Value::String("site-sql-profile".into());
    data["versions"] = toml::Value::Array(vec![toml::Value::String("16.99".into())]);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("engine.toml");
    std::fs::write(&path, toml::to_string(&data).unwrap()).unwrap();
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_native-sql-in"));
    let output = std::process::Command::new(binary)
        .args(["--poll-source", "--profile"])
        .arg(&path)
        .args(["--package-manifest", "adapter.exe", &"0".repeat(64), "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let m: kyubi_core::adapter::AdapterManifest =
        toml::from_str(&String::from_utf8(output.stdout).unwrap()).unwrap();
    assert_eq!(m.setup.id, "site-sql-profile");
    assert_eq!(m.compatibility.speaks[0].accepted, ["16.99"]);
    let kyubi_core::adapter::EntryPoint::Native { arguments, .. } = m.entry else {
        panic!("native profile expected")
    };
    assert!(arguments.iter().any(|a| a == "--profile-data"));
    std::fs::write(path, "no longer a valid profile").unwrap();
    let args = arguments.into_iter().map(|a| match a.as_str() {
        "{request_bytes}" | "{response_bytes}" => "1048576".into(),
        "{json_depth}" => "32".into(),
        _ => a,
    });
    let mut child = std::process::Command::new(binary)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let request = kyubi_core::adapter_source::SourceRequest {
        version: 4,
        request_id: 1,
        operation: kyubi_core::adapter_source::SourceOperation::Describe {},
    };
    let mut bytes = serde_json::to_vec(&request).unwrap();
    bytes.push(b'\n');
    let close = kyubi_core::adapter_source::SourceRequest {
        version: 4,
        request_id: 2,
        operation: kyubi_core::adapter_source::SourceOperation::Close {},
    };
    bytes.extend(serde_json::to_vec(&close).unwrap());
    bytes.push(b'\n');
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let reply: serde_json::Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(reply["result"]["id"], "site-sql-profile");
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_process::conformance::qualify_replay_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-sql-in")),
        native_sql_in::manifest,
        &root.join("connectors/native-sql-in/smoke.toml"),
        "native-sql-in-postgres",
    )
    .await;
}
