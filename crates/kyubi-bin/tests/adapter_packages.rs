//! Normal CLI package workflow; inert artifact bytes are never executed.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter::{
    AdapterManifest, EntryPoint, MANIFEST_FILE, PACKAGE_VERSION, PackageFile, ReadCapability,
    ResourceKind,
};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupField, SetupValueKind};
use sha2::{Digest, Sha256};
use std::{fs, num::NonZeroUsize, path::Path, process::Command};

fn candidate(root: &Path, id: &str) -> std::path::PathBuf {
    let source = root.join(id);
    fs::create_dir(&source).unwrap();
    let bytes = b"Inert fixture, never executable";
    fs::write(source.join("bridge.jar"), bytes).unwrap();
    let manifest = AdapterManifest {
        position_bytes: None,
        sections: Default::default(),
        data: Default::default(),
        implementation_version: None,
        compatibility: Default::default(),
        outage_heartbeat_ms: None,
        performance: Some(
            serde_json::from_str(include_str!("../../../testdata/source-rating.json")).unwrap(),
        ),
        channel_setup: None,
        credentials: vec![],
        format_version: PACKAGE_VERSION,
        id: id.into(),
        version: "1.0.0".into(),
        publisher: "Disposable test".into(),
        contract: "source-v3".into(),
        protocols: vec!["fixture".into()],
        platforms: vec!["portable".into()],
        resources: ResourceKind::Signals,
        sink: None,
        command: None,
        capabilities: vec![ReadCapability::Read],
        setup: SetupAdapter {
            device_identity: Vec::new(),
            id: id.into(),
            label: "Inert fixture".into(),
            description: "Not a driver qualification".into(),
            fields: vec![SetupField {
                essential: None,
                draft: None,
                id: "endpoint".into(),
                label: "Endpoint".into(),
                help: "Test metadata only".into(),
                required: true,
                max_bytes: NonZeroUsize::new(256).unwrap(),
                kind: SetupValueKind::Text,
                default: None,
                apply: None,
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
    invoke_command(root, "adapters", args, success)
}

fn invoke_command(root: &Path, command: &str, args: &[&str], success: bool) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .env("XDG_CONFIG_HOME", root.join("isolated-profile"))
        .arg("--config")
        .arg(root.join("channels.toml"))
        .arg(command)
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

#[test]
fn setup_metadata_comes_only_from_verified_installed_packages() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    workspace(root);
    let list = || invoke_command(root, "adapter-settings", &["list"], true);
    assert!(!list().contains("fixture-"));
    assert!(!root.join("state/adapter-packages").exists());
    for (id, setup) in [
        ("fixture-read", false),
        ("fixture-setup-a", true),
        ("fixture-setup-b", true),
    ] {
        let package = candidate(root, id);
        if setup {
            let file = package.join(MANIFEST_FILE);
            let mut manifest: AdapterManifest =
                toml::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            manifest.capabilities.push(ReadCapability::Setup);
            fs::write(file, toml::to_string(&manifest).unwrap()).unwrap();
        }
        let source = package.to_str().unwrap();
        let review: serde_json::Value =
            serde_json::from_str(&invoke(root, &["review", source, "--json"], true)).unwrap();
        invoke(
            root,
            &[
                "install",
                source,
                "--confirm",
                review["review"].as_str().unwrap(),
                "--trust-code",
            ],
            true,
        );
    }
    let listed = list();
    assert!(listed.contains("fixture-setup-a") && listed.contains("fixture-setup-b"));
    assert!(!listed.contains("fixture-read"));
    let output = root.join("settings.toml");
    invoke_command(
        root,
        "adapter-settings",
        &[
            "template",
            "--adapter",
            "fixture-setup-b",
            output.to_str().unwrap(),
        ],
        true,
    );
    let template = fs::read_to_string(&output).unwrap();
    assert!(template.contains("fixture-setup-b") && template.contains("endpoint"));
    // Multiple installed versions must remain listable without selecting one
    // by registry order, and an unrelated adapter must remain usable.
    let source = root.join("fixture-setup-b");
    let manifest_path = source.join(MANIFEST_FILE);
    let mut manifest: AdapterManifest =
        toml::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest.version = "2.0.0".into();
    manifest.setup.label = "Changed declaration".into();
    fs::write(&manifest_path, toml::to_string(&manifest).unwrap()).unwrap();
    let source = source.to_str().unwrap();
    let review: serde_json::Value =
        serde_json::from_str(&invoke(root, &["review", source, "--json"], true)).unwrap();
    invoke(
        root,
        &[
            "install",
            source,
            "--confirm",
            review["review"].as_str().unwrap(),
            "--trust-code",
        ],
        true,
    );
    let listed = list();
    assert!(listed.contains("1.0.0") && listed.contains("2.0.0"));
    let second = root.join("second.toml");
    let ambiguous = invoke_command(
        root,
        "adapter-settings",
        &[
            "template",
            "--adapter",
            "fixture-setup-b",
            second.to_str().unwrap(),
        ],
        false,
    );
    assert!(ambiguous.contains("choose --version"), "{ambiguous}");
    assert!(!second.exists());
    invoke_command(
        root,
        "adapter-settings",
        &[
            "template",
            "--adapter",
            "fixture-setup-b",
            "--version",
            "2.0.0",
            second.to_str().unwrap(),
        ],
        true,
    );
    let first: toml::Value = toml::from_str(&template).unwrap();
    let second: toml::Value = toml::from_str(&fs::read_to_string(second).unwrap()).unwrap();
    assert_ne!(first["declaration_digest"], second["declaration_digest"]);
    invoke_command(
        root,
        "adapter-settings",
        &[
            "template",
            "--adapter",
            "fixture-setup-a",
            root.join("other.toml").to_str().unwrap(),
        ],
        true,
    );
    assert!(!root.join("raw").exists());
    let packages: serde_json::Value =
        serde_json::from_str(&invoke(root, &["list", "--json"], true)).unwrap();
    let digest = packages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["manifest"]["id"] == "fixture-setup-b")
        .unwrap()["digest"]
        .as_str()
        .unwrap();
    fs::write(
        root.join("state/adapter-packages/objects")
            .join(digest)
            .join("bridge.jar"),
        "tampered",
    )
    .unwrap();
    let failure = invoke_command(root, "adapter-settings", &["list"], false);
    assert!(
        failure.contains("integrity") || failure.contains("length") || failure.contains("hash"),
        "{failure}"
    );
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
    // A credential-aware package is admitted without executing its inert artifact.
    let manifest_file = package.join(MANIFEST_FILE);
    let mut manifest: AdapterManifest =
        toml::from_str(&fs::read_to_string(&manifest_file).unwrap()).unwrap();
    manifest.format_version = kyubi_adapter_contract::adapter::CREDENTIAL_PACKAGE_VERSION;
    manifest.contract = "source-v4".into();
    manifest.setup.fields.push(SetupField {
        essential: None,
        draft: None,
        id: "token".into(),
        label: "Token reference".into(),
        help: "Optional reference".into(),
        required: false,
        max_bytes: NonZeroUsize::new(128).unwrap(),
        kind: SetupValueKind::Reference,
        default: None,
        apply: None,
    });
    manifest
        .credentials
        .push(kyubi_credentials::CredentialDeclaration {
            field: "token".into(),
            purpose: kyubi_credentials::CredentialPurpose::Token,
            value_max_bytes: NonZeroUsize::new(64).unwrap(),
        });
    fs::write(&manifest_file, toml::to_string(&manifest).unwrap()).unwrap();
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
    let mut document: kyubi_adapter_contract::installed_sources::SourceCandidate =
        toml::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    document.connections[0].enabled = false;
    document.connections[0]
        .settings
        .values
        .insert("endpoint".into(), "fixture://offline".into());
    document.connections[0].policy.interval_ms = std::num::NonZeroU64::new(321).unwrap();
    for reference in ["unknown:TEST_REFERENCE", "env:", "inline-private-value"] {
        document.connections[0]
            .settings
            .values
            .insert("token".into(), reference.into());
        fs::write(&file, toml::to_string_pretty(&document).unwrap()).unwrap();
        let error = connection(&["review", file.to_str().unwrap()], false);
        if reference.starts_with("unknown:") {
            assert!(error.contains(reference));
        }
        assert!(!error.contains("inline-private-value"));
    }
    // Review validates a registered reference without looking up its absent value.
    document.connections[0].settings.values.insert(
        "token".into(),
        "env:KYUBI_TASK_006_ABSENT_DURING_REVIEW".into(),
    );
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
    let retained: kyubi_adapter_contract::installed_sources::SourceCandidate =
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
            kyubi_wal::tail::last_record::<kyubi_context_contract::context_audit::MappingChange>(
                &root.join("state/mapping-history"),
                kyubi_core::LogKind::Mapping,
                policy.storage,
                &Default::default(),
                |b| b.plaintext("test fixture"),
            )
            .map(|value| {
                value.map(
                    |(log, change)| kyubi_config::workspace_snapshot::MappingAudit {
                        log,
                        bundle: change.sealed_bundle().map(Into::into),
                    },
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
    fs::write(&runtime, b"inert; disabled connection never executes").unwrap();
    workspace_source_settings_require_exact_review(root);
}

fn workspace_source_settings_require_exact_review(root: &Path) {
    let collection = root.join("workspace-collection.json");
    let exported = invoke_command(
        root,
        "workspace",
        &["export", "--out", collection.to_str().unwrap()],
        true,
    );
    let opening = |prefix: &str| {
        exported
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap()
            .to_owned()
    };
    let base = opening("Collection base: ");
    let mapping = root.join("workspace-mapping.csv");
    fs::write(
        &mapping,
        kyubi_mapping_csv::write_mapping_with_metadata(
            &schema_fixture::schema(),
            &[],
            Some(&kyubi_context::mapping_revision::ExportMetadata {
                base_digest: opening("Mapping base: "),
                captured_at: "Disposable review fixture".into(),
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let mut desired: serde_json::Value =
        serde_json::from_slice(&fs::read(&collection).unwrap()).unwrap();
    desired["installed"]["source"][0]["policy"]["interval_ms"] = 654.into();
    desired["installed"]["source"][0]["policy"]["channels"] = 1.into();
    let source_id = desired["installed"]["source"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    desired["source_catalog"][&source_id] = serde_json::json!([
        {"protocol":{"namespace":"fixture"},"address":"opaque:a","encoding":"u64be"},
        {"protocol":{"namespace":"fixture"},"address":"opaque:b","encoding":"u64be"},
        {"protocol":{"namespace":"fixture"},"address":"opaque:c","encoding":"u64be"}
    ]);
    let candidate = serde_json::to_vec_pretty(&desired).unwrap();
    fs::write(&collection, &candidate).unwrap();
    let args = [
        "apply",
        mapping.to_str().unwrap(),
        "--collection",
        collection.to_str().unwrap(),
        "--collection-base",
        base.as_str(),
        "--by",
        "fixture-operator",
    ];
    let pointer = root.join("state/mapping.csv.bundles/current");
    let original = fs::read(&pointer).unwrap();
    let unreviewed = invoke_command(
        root,
        "workspace",
        &[args.as_slice(), &["--yes"]].concat(),
        false,
    );
    assert!(unreviewed.contains("--settings-review"), "{unreviewed}");
    assert_eq!(fs::read(&pointer).unwrap(), original);
    let preview = invoke_command(root, "workspace", &args, true);
    assert!(preview.contains("policy.interval_ms"), "{preview}");
    assert!(preview.contains("Catalogue"), "{preview}");
    // Unselected inventory still belongs to the declared package schema. It
    // never escapes validation merely because this connection is disabled.
    for field in ["settings", "protocol"] {
        let mut invalid = desired.clone();
        invalid["source_catalog"][&source_id][1][field] = if field == "settings" {
            serde_json::json!({"undeclared":"fixture-sensitive-catalogue-value"})
        } else {
            serde_json::json!({"namespace":"undeclared"})
        };
        fs::write(&collection, serde_json::to_vec(&invalid).unwrap()).unwrap();
        let refused = invoke_command(root, "workspace", &args, false);
        assert!(
            refused.contains(if field == "settings" {
                "does not declare per-channel"
            } else {
                "not declared"
            }),
            "{refused}"
        );
        assert!(!refused.contains("fixture-sensitive-catalogue-value"));
        assert_eq!(fs::read(&pointer).unwrap(), original);
    }
    let mut invalid = desired.clone();
    invalid["installed"]["source"][0]["settings"]["values"]["undeclared"] =
        "fixture-sensitive-value".into();
    fs::write(&collection, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let refused = invoke_command(root, "workspace", &args, false);
    assert!(refused.contains("missing/unknown setting"), "{refused}");
    assert!(!refused.contains("fixture-sensitive-value"));
    assert_eq!(fs::read(&pointer).unwrap(), original);
    fs::write(&collection, &candidate).unwrap();
    fs::write(
        root.join("inert-runtime"),
        b"different unreviewed executable",
    )
    .unwrap();
    let refused = invoke_command(root, "workspace", &args, false);
    assert!(refused.contains("Runtime executable changed"), "{refused}");
    assert_eq!(fs::read(&pointer).unwrap(), original);
    fs::write(
        root.join("inert-runtime"),
        b"inert; disabled connection never executes",
    )
    .unwrap();
    let digest = preview
        .lines()
        .find_map(|line| line.strip_prefix("Settings review: "))
        .unwrap();
    fs::write(&collection, [&candidate[..], b"\n"].concat()).unwrap();
    invoke_command(
        root,
        "workspace",
        &[args.as_slice(), &["--yes", "--settings-review", digest]].concat(),
        false,
    );
    assert_eq!(fs::read(&pointer).unwrap(), original);
    fs::write(&collection, &candidate).unwrap();
    invoke_command(
        root,
        "workspace",
        &[args.as_slice(), &["--yes", "--settings-review", digest]].concat(),
        true,
    );
    assert_ne!(fs::read(&pointer).unwrap(), original);
    let reopened = root.join("catalogue-reopened.json");
    invoke_command(
        root,
        "workspace",
        &["export", "--out", reopened.to_str().unwrap()],
        true,
    );
    let reopened: serde_json::Value =
        serde_json::from_slice(&fs::read(&reopened).unwrap()).unwrap();
    assert_eq!(reopened["source_catalog"], desired["source_catalog"]);
    assert_eq!(reopened["installed"]["source"][0]["enabled"], false);
    let committed = fs::read(&pointer).unwrap();
    let stale = invoke_command(
        root,
        "workspace",
        &[args.as_slice(), &["--yes", "--settings-review", digest]].concat(),
        false,
    );
    // Retained inventory adds suggested mapping rows in this revision, so both
    // bases advance. Either stale base must refuse the old proposal unchanged.
    assert!(
        stale.contains("configuration changed") || stale.contains("stale mapping base"),
        "{stale}"
    );
    assert_eq!(fs::read(&pointer).unwrap(), committed);
    assert!(
        !root.join("raw").exists(),
        "disabled package must not execute during configuration review"
    );
}

#[test]
fn installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    workspace(root);
    let package = candidate(root, "delivery-fixture");
    let script = include_bytes!("../../../testdata/sink_fixture.py");
    fs::write(package.join("bridge.jar"), script).unwrap();
    let path = package.join(MANIFEST_FILE);
    let mut manifest: AdapterManifest =
        toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest.format_version = kyubi_adapter_contract::adapter::CREDENTIAL_PACKAGE_VERSION;
    manifest.contract = kyubi_adapter_contract::adapter_sink::CONTRACT.into();
    manifest.resources = ResourceKind::Sink;
    manifest.capabilities.clear();
    manifest.sink = Some(kyubi_adapter_contract::adapter_sink::Declaration {
        capabilities: [
            kyubi_adapter_contract::adapter_sink::Capability::Validate,
            kyubi_adapter_contract::adapter_sink::Capability::Deliver,
        ]
        .into_iter()
        .collect(),
        policy: toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap(),
    });
    manifest.files[0].sha256 =
        kyubi_core::Hash32::from_bytes(Sha256::digest(script).into()).to_string();
    manifest.files[0].bytes = script.len() as u64;
    fs::write(path, toml::to_string(&manifest).unwrap()).unwrap();
    let review: serde_json::Value = serde_json::from_str(&invoke(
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
            review["review"].as_str().unwrap(),
            "--trust-code",
        ],
        true,
    );
    let candidate = root.join("destination.toml");
    let program = std::env::var("KYUBI_TEST_PLUGIN_PYTHON").unwrap();
    let connection = |args: &[&str], success| invoke_command(root, "connections", args, success);
    connection(
        &[
            "template",
            candidate.to_str().unwrap(),
            "--adapter",
            "delivery-fixture",
            "--version",
            "1.0.0",
            "--id",
            "destination",
            "--program",
            &program,
        ],
        true,
    );
    let mut desired: kyubi_adapter_contract::installed_sources::SourceCandidate =
        toml::from_str(&fs::read_to_string(&candidate).unwrap()).unwrap();
    assert_eq!(desired.connections[0].resource, ResourceKind::Sink);
    desired.connections[0]
        .settings
        .values
        .insert("endpoint".into(), "fixture://destination".into());
    fs::write(&candidate, toml::to_string(&desired).unwrap()).unwrap();
    let reviewed = connection(&["review", candidate.to_str().unwrap()], true);
    let digest = reviewed
        .lines()
        .find_map(|line| line.strip_prefix("Review digest: "))
        .unwrap();
    assert!(
        connection(
            &["test", candidate.to_str().unwrap(), "--trust-runtime"],
            true
        )
        .contains("Destination destination: settings valid, not connected")
    );
    assert!(
        !root.join("raw").exists(),
        "validation never starts ingestion"
    );
    connection(
        &[
            "apply",
            candidate.to_str().unwrap(),
            "--confirm",
            digest,
            "--trust-runtime",
            "--by",
            "fixture-operator",
        ],
        true,
    );
    let reopened = root.join("reopened.toml");
    connection(&["export", reopened.to_str().unwrap()], true);
    let saved: kyubi_adapter_contract::installed_sources::SourceCandidate =
        toml::from_str(&fs::read_to_string(reopened).unwrap()).unwrap();
    assert_eq!(saved.connections, desired.connections);
    assert!(
        connection(
            &[
                "apply",
                candidate.to_str().unwrap(),
                "--confirm",
                digest,
                "--trust-runtime"
            ],
            false
        )
        .contains("stale")
    );
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
