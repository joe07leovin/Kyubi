//! Normal CLI package workflow; inert artifact bytes are never executed.
#![allow(clippy::unwrap_used)]
use kyubi_core::adapter::{
    AdapterManifest, EntryPoint, MANIFEST_FILE, PACKAGE_VERSION, PackageFile, ReadCapability,
    ResourceKind,
};
use kyubi_core::connection_setup::{SetupAdapter, SetupField, SetupValueKind};
use sha2::{Digest, Sha256};
use std::{fs, num::NonZeroUsize, path::Path, process::Command};

fn candidate(root: &Path, id: &str) -> std::path::PathBuf {
    let source = root.join(id);
    fs::create_dir(&source).unwrap();
    let bytes = b"Inert fixture, never executable";
    fs::write(source.join("bridge.jar"), bytes).unwrap();
    let manifest = AdapterManifest {
        format_version: PACKAGE_VERSION,
        id: id.into(),
        version: "1.0.0".into(),
        publisher: "Disposable test".into(),
        contract: "source-v1".into(),
        protocols: vec!["fixture".into()],
        platforms: vec!["portable".into()],
        resources: ResourceKind::Signals,
        capabilities: vec![ReadCapability::Read],
        setup: SetupAdapter {
            id: id.into(),
            label: "Inert fixture".into(),
            description: "Not a driver qualification".into(),
            fields: vec![SetupField {
                id: "endpoint".into(),
                label: "Endpoint".into(),
                help: "Test metadata only".into(),
                required: true,
                max_bytes: NonZeroUsize::new(256).unwrap(),
                kind: SetupValueKind::Text,
                default: None,
            }],
            actions: vec![],
        },
        entry: EntryPoint::Runtime {
            runtime: "fixture-unavailable-runtime".into(),
            artifact: "bridge.jar".into(),
            arguments: vec![],
        },
        files: vec![PackageFile {
            path: "bridge.jar".into(),
            sha256: kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()).to_string(),
            bytes: bytes.len() as u64,
        }],
    };
    fs::write(
        source.join(MANIFEST_FILE),
        toml::to_string(&manifest).unwrap(),
    )
    .unwrap();
    source
}

fn invoke(root: &Path, args: &[&str], success: bool) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .env("XDG_CONFIG_HOME", root.join("isolated-profile"))
        .arg("--config")
        .arg(root.join("channels.toml"))
        .arg("adapters")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.success(), success, "{output:?}");
    String::from_utf8(if success {
        output.stdout
    } else {
        output.stderr
    })
    .unwrap()
}

fn workspace(root: &Path) {
    fs::write(
        root.join("channels.toml"),
        format!(
            "[edge]\nid='package-cli-test'\nstate_dir={:?}\nlog_dir={:?}\n",
            root.join("state"),
            root.join("raw")
        ),
    )
    .unwrap();
}

#[test]
fn cli_review_trust_install_reopen_and_integrity_refusals() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    workspace(root);
    let source = candidate(root, "fixture-a");
    let source = source.to_str().unwrap();
    let empty: serde_json::Value =
        serde_json::from_str(&invoke(root, &["list", "--json"], true)).unwrap();
    assert_eq!(empty, serde_json::json!([]));
    assert!(!root.join("state/adapter-packages").exists());
    let review: serde_json::Value =
        serde_json::from_str(&invoke(root, &["review", source, "--json"], true)).unwrap();
    let digest = review["review"].as_str().unwrap();
    assert!(invoke(root, &["install", source, "--confirm", digest], false).contains("trust"));
    assert!(
        invoke(
            root,
            &["install", source, "--confirm", "wrong", "--trust-code"],
            false
        )
        .contains("review")
    );
    let installed: serde_json::Value = serde_json::from_str(&invoke(
        root,
        &[
            "install",
            source,
            "--confirm",
            digest,
            "--trust-code",
            "--json",
        ],
        true,
    ))
    .unwrap();
    let listed: serde_json::Value =
        serde_json::from_str(&invoke(root, &["list", "--json"], true)).unwrap();
    assert_eq!(listed, serde_json::json!([installed]));
    assert!(!root.join("raw").exists(), "installation must not collect");
    fs::write(Path::new(source).join("bridge.jar"), "changed").unwrap();
    assert!(!invoke(root, &["review", source], false).is_empty());
    let listed_again: serde_json::Value =
        serde_json::from_str(&invoke(root, &["list", "--json"], true)).unwrap();
    assert_eq!(listed, listed_again);
    let registry = root.join("state/adapter-packages/installed.toml");
    fs::write(registry, "not valid = [").unwrap();
    assert!(!invoke(root, &["list"], false).is_empty());
}

#[test]
fn cli_rejects_stale_registry_and_invalid_configuration_without_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    workspace(root);
    let a = candidate(root, "fixture-a");
    let b = candidate(root, "fixture-b");
    let review = |path: &Path| -> serde_json::Value {
        serde_json::from_str(&invoke(
            root,
            &["review", path.to_str().unwrap(), "--json"],
            true,
        ))
        .unwrap()
    };
    let before = review(&a);
    let other = review(&b);
    invoke(
        root,
        &[
            "install",
            b.to_str().unwrap(),
            "--confirm",
            other["review"].as_str().unwrap(),
            "--trust-code",
        ],
        true,
    );
    assert!(
        invoke(
            root,
            &[
                "install",
                a.to_str().unwrap(),
                "--confirm",
                before["review"].as_str().unwrap(),
                "--trust-code",
            ],
            false,
        )
        .contains("review")
    );
    fs::write(root.join("channels.toml"), "broken = [").unwrap();
    assert!(!invoke(root, &["list"], false).is_empty());
}
