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
        credentials: vec![],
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

#[test]
fn installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    workspace(root);
    fs::create_dir(root.join("state")).unwrap();
    let original_rules = b"retained legacy rule bytes";
    fs::write(root.join("state/site-rules.csv"), original_rules).unwrap();
    let package = candidate(root, "source-config-fixture");
    let reviewed: serde_json::Value = serde_json::from_str(&invoke(
        root,
        &["review", package.to_str().unwrap(), "--json"],
        true,
    ))
    .unwrap();
    invoke(
        root,
        &[
            "install",
            package.to_str().unwrap(),
            "--confirm",
            reviewed["review"].as_str().unwrap(),
            "--trust-code",
        ],
        true,
    );
    let runtime = root.join("inert-runtime");
    fs::write(&runtime, b"inert; disabled connection never executes").unwrap();
    let file = root.join("sources.toml");
    let connection = |args: &[&str], success: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_kyubi"))
            .env("XDG_CONFIG_HOME", root.join("isolated-profile"))
            .arg("--config")
            .arg(root.join("channels.toml"))
            .arg("connections")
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
    };
    connection(
        &[
            "template",
            file.to_str().unwrap(),
            "--adapter",
            "source-config-fixture",
            "--version",
            "1.0.0",
            "--id",
            "external-device",
            "--program",
            runtime.to_str().unwrap(),
        ],
        true,
    );
    let mut document: kyubi_core::installed_sources::SourceCandidate =
        toml::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    document.connections[0].enabled = false;
    document.connections[0]
        .settings
        .values
        .insert("endpoint".into(), "fixture://offline".into());
    document.connections[0].policy.interval_ms = std::num::NonZeroU64::new(321).unwrap();
    fs::write(&file, toml::to_string_pretty(&document).unwrap()).unwrap();
    let review = connection(&["review", file.to_str().unwrap()], true);
    let digest = review
        .lines()
        .find_map(|l| l.strip_prefix("Review digest: "))
        .unwrap();
    connection(
        &[
            "apply",
            file.to_str().unwrap(),
            "--confirm",
            digest,
            "--trust-runtime",
            "--by",
            "fixture-operator",
        ],
        true,
    );
    assert!(connection(&["list"], true).contains("external-device"));
    let pointer = fs::read_to_string(root.join("state/mapping.csv.bundles/current")).unwrap();
    assert_eq!(
        fs::read(
            root.join("state/mapping.csv.bundles")
                .join(pointer.trim())
                .join("site-rules.csv")
        )
        .unwrap(),
        original_rules
    );
    assert!(
        connection(
            &[
                "apply",
                file.to_str().unwrap(),
                "--confirm",
                digest,
                "--trust-runtime"
            ],
            false
        )
        .contains("stale")
    );
    let exported = root.join("reopened.toml");
    connection(&["export", exported.to_str().unwrap()], true);
    let retained: kyubi_core::installed_sources::SourceCandidate =
        toml::from_str(&fs::read_to_string(&exported).unwrap()).unwrap();
    assert_eq!(retained.connections, document.connections);
    assert_eq!(retained.runtimes, document.runtimes);
    assert_ne!(retained.expected, document.expected);
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let snapshot = kyubi_config::workspace_snapshot::read_verified(
        &root.join("state/mapping.csv"),
        &fs::read(root.join("channels.toml")).unwrap(),
        &kyubi_core::EdgeId::new("package-cli-test").unwrap(),
        &policy,
        || {
            kyubi_wal::mapping_audit::last_audit(
                &root.join("state/mapping-history"),
                policy.storage,
            )
            .map(|value| {
                value.map(
                    |(log, change)| kyubi_config::workspace_snapshot::MappingAudit { log, change },
                )
            })
        },
    )
    .unwrap();
    assert!(
        !snapshot.revision.is_empty(),
        "shared gateway reader accepts the sealed v2 bundle"
    );
    fs::write(&runtime, b"changed runtime").unwrap();
    assert!(
        connection(&["review", exported.to_str().unwrap()], false)
            .contains("Runtime executable changed")
    );
    let before = fs::read(root.join("state/adapter-packages/installed.toml")).unwrap();
    assert!(
        connection(
            &[
                "apply",
                exported.to_str().unwrap(),
                "--confirm",
                digest,
                "--trust-runtime"
            ],
            false
        )
        .contains("Runtime executable changed")
    );
    assert_eq!(
        before,
        fs::read(root.join("state/adapter-packages/installed.toml")).unwrap()
    );
}
