//! Composition integration without Docker or PLC network access.
use super::*;
use crate::cli::{RunArgs, WorkspaceApplyArgs};
use kyubi_core::mapping_revision::ExportMetadata;
use kyubi_core::mapping_rules::RawMappingRow;

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            r#"[edge]
id = "test-edge"
enterprise = "gis"
site = "pbg"
state_dir = {:?}
log_dir = {:?}
[[opcua.device]]
id = "plc"
endpoint = "opc.tcp://127.0.0.1:59999"
security = {{ mode = "none", acknowledge_insecure = true }}
identity = {{ kind = "anonymous" }}
publishing_interval_ms = 1000
[[opcua.device.channel]]
node = "nsu=urn:test;s=A"
encoding = "f64be"
sampling_interval_ms = 100
queue_size = 42
[[opcua.device.channel]]
node = "nsu=urn:test;s=B"
encoding = "f64be"
sampling_interval_ms = 200
queue_size = 33
"#,
            dir.path().join("state"),
            dir.path().join("state/raw")
        ),
    )
    .unwrap();
    (dir, config)
}
fn setup(config: &Path) -> crate::run::Setup {
    crate::run::prepare_setup(
        config,
        &RunArgs {
            business_ingress: None,
            edge: None,
            handover_timeout_ms: None,
        },
    )
    .unwrap()
}
fn draft(config: &Path, out: &Path) {
    let rows: Vec<_> = ["A", "B", "C", "D"]
        .iter()
        .map(|name| RawMappingRow {
            row: 2,
            device: "plc".into(),
            address: format!("nsu=urn:test;s={name}"),
            site: "pbg".into(),
            area: "mixing".into(),
            unit: "u200".into(),
            equipment: "tk-201".into(),
            signal: name.to_lowercase(),
            status: if ["A", "B"].contains(name) {
                "confirmed"
            } else {
                "suggested"
            }
            .into(),
            ..Default::default()
        })
        .collect();
    let meta = ExportMetadata {
        base_digest: mapping_commit::head_digest(&crate::state::store(config)).unwrap(),
        captured_at: "2026-11-03 00:00 UTC".into(),
    };
    std::fs::write(
        out,
        kyubi_mapping_csv::write_mapping_with_metadata(
            &MappingSchema::current(),
            &rows,
            Some(&meta),
        )
        .unwrap(),
    )
    .unwrap();
}
fn inputs(config: &Path, root: &Path) -> WorkspaceApplyArgs {
    let store = crate::state::store(config);
    let mut doc = capture(config, &store).unwrap();
    doc.devices[0].channels[0].enabled = false;
    doc.devices[0].channels.extend([
        Channel {
            node: "nsu=urn:test;s=C".into(),
            encoding: "f64be".into(),
            enabled: true,
            sampling_interval_ms: Some(150),
            queue_size: Some(50),
        },
        Channel {
            node: "nsu=urn:test;s=D".into(),
            encoding: "f64be".into(),
            enabled: false,
            sampling_interval_ms: None,
            queue_size: None,
        },
    ]);
    let collection = root.join("collection.json");
    let mapping = root.join("draft.csv");
    std::fs::write(&collection, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    draft(config, &mapping);
    let base = collection_head(config, &store).unwrap();
    let settings_review = settings_review_digest(
        &base,
        &std::fs::read(&collection).unwrap(),
        &std::fs::read(&mapping).unwrap(),
    )
    .unwrap();
    WorkspaceApplyArgs {
        mapping,
        collection,
        collection_base: base,
        settings_review: Some(settings_review),
        yes: true,
        by: Some("tester".into()),
    }
}

#[test]
fn apply_pins_collection_and_mapping_preserves_rates_and_legacy_import_keeps_collection() {
    let (dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let before = setup(&config);
    let args = inputs(&config, dir.path());
    let collection_text = std::fs::read_to_string(&args.collection).unwrap();
    assert!(!collection_text.contains("WORKSPACE_TEST_PASSWORD"));
    assert!(!collection_text.contains("reader"));
    assert!(!collection_text.contains("endpoint"));
    let mut preview = WorkspaceApplyArgs { yes: false, ..args };
    apply(&config, &preview).unwrap();
    let store = crate::state::store(&config);
    assert!(mapping_bundle::current_name(&store).unwrap().is_none());
    preview.yes = true;
    apply(&config, &preview).unwrap();
    assert_eq!(std::fs::read(&config).unwrap(), original);
    let after = setup(&config);
    assert_eq!(
        before.devices[0].channels[0].node.to_string(),
        "nsu=urn:test;s=A"
    );
    assert_eq!(before.devices[0].channels.len(), 2); // Already-running snapshot stays intact.
    let active = &after.devices[0];
    assert_eq!(
        active
            .channels
            .iter()
            .map(|c| c.node.to_string())
            .collect::<Vec<_>>(),
        vec!["nsu=urn:test;s=B", "nsu=urn:test;s=C"]
    );
    assert_eq!(active.channels[0].sampling_interval.as_millis(), 200);
    assert_eq!(active.channels[0].queue_size.get(), 33);
    assert_eq!(active.channels[1].sampling_interval.as_millis(), 150);
    assert_eq!(active.channels[1].queue_size.get(), 50);
    let effective = load(&config).unwrap();
    let held = mapping_bundle::current(&store).unwrap();
    let selected = sources(&effective);
    let mapped = crate::log_view::mappings_at(&held.mapping, &effective, &selected).unwrap();
    assert_eq!(mapped.len(), 1); // A stays approved but disabled; C is collected unresolved.
    assert_eq!(mapped[0].address.as_str(), "nsu=urn:test;s=B");
    let collection = mapping_bundle::read_collection(&store).unwrap().unwrap();
    let saved = std::fs::read(&held.mapping).unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping(&saved).unwrap();
    rows[1].area = "salts".into();
    let meta = ExportMetadata {
        base_digest: mapping_commit::head_digest(&store).unwrap(),
        captured_at: "2026-11-03 00:01 UTC".into(),
    };
    let legacy = dir.path().join("legacy.csv");
    std::fs::write(
        &legacy,
        kyubi_mapping_csv::write_mapping_with_metadata(
            &MappingSchema::current(),
            &rows,
            Some(&meta),
        )
        .unwrap(),
    )
    .unwrap();
    crate::mapping_import::run_with(
        &config,
        &crate::cli::MappingImportArgs {
            file: legacy,
            yes: true,
            into: None,
            demo_plant: false,
            by: Some("tester".into()),
            edge: None,
            allow_unprotected: false,
        },
        &mut std::io::empty(),
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        mapping_bundle::read_collection(&store).unwrap().unwrap(),
        collection
    );
    mapping_commit::verify_active(&store).unwrap();
    assert_eq!(
        setup(&config).devices[0].channels,
        after.devices[0].channels
    );
}

#[test]
fn stale_collection_and_mapping_and_external_config_changes_are_refused_without_activation() {
    let (dir, config) = fixture();
    let args = inputs(&config, dir.path());
    apply(&config, &args).unwrap();
    let store = crate::state::store(&config);
    let name = mapping_bundle::current_name(&store).unwrap();
    let history =
        crate::mapping_history::last(&crate::mapping_history::dir_beside(&store)).unwrap();
    let stale = apply(&config, &args).unwrap_err();
    assert!(
        matches!(
            stale.downcast_ref::<kyubi_core::MappingApplyError>(),
            Some(kyubi_core::MappingApplyError::StaleBase { .. })
        ),
        "{stale:#}"
    );
    let mut refreshed = args;
    draft(&config, &refreshed.mapping); // Same mapping base, stale collection-only base.
    assert!(
        apply(&config, &refreshed)
            .unwrap_err()
            .to_string()
            .contains("collection configuration changed")
    );
    assert_eq!(mapping_bundle::current_name(&store).unwrap(), name);
    assert_eq!(
        crate::mapping_history::last(&crate::mapping_history::dir_beside(&store)).unwrap(),
        history
    );
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        text.replace(
            "publishing_interval_ms = 1000",
            "publishing_interval_ms = 500",
        ),
    )
    .unwrap();
    assert!(
        load(&config)
            .unwrap_err()
            .to_string()
            .contains("connection configuration changed")
    );
    refreshed.collection_base = collection_head(&config, &store).unwrap();
    assert!(apply(&config, &refreshed).is_err()); // Old draft is still bound to old connection config.
    let mut doc = capture(&config, &store).unwrap();
    doc.devices[0].channels[1].enabled = false;
    std::fs::write(&refreshed.collection, serde_json::to_vec(&doc).unwrap()).unwrap();
    apply(&config, &refreshed).unwrap();
    assert_eq!(setup(&config).devices[0].channels.len(), 1);
}

#[test]
fn empty_mapping_and_empty_collection_are_explicit_valid_revisions_and_bad_inputs_do_not_apply() {
    let (dir, config) = fixture();
    let mut args = inputs(&config, dir.path());
    let mut doc = capture(&config, &crate::state::store(&config)).unwrap();
    for channel in &mut doc.devices[0].channels {
        channel.enabled = false;
    }
    std::fs::write(&args.collection, serde_json::to_vec(&doc).unwrap()).unwrap();
    let meta = ExportMetadata {
        base_digest: "none".into(),
        captured_at: "2026-11-03 00:00 UTC".into(),
    };
    std::fs::write(
        &args.mapping,
        kyubi_mapping_csv::write_mapping_with_metadata(&MappingSchema::current(), &[], Some(&meta))
            .unwrap(),
    )
    .unwrap();
    apply(&config, &args).unwrap();
    assert!(sources(&load(&config).unwrap()).is_empty());
    assert!(
        crate::run::prepare_setup(
            &config,
            &RunArgs {
                business_ingress: None,
                edge: None,
                handover_timeout_ms: None
            }
        )
        .is_ok()
    );
    let store = crate::state::store(&config);
    let name = mapping_bundle::current_name(&store).unwrap();
    for json in [
        r#"{"version":99,"config_digest":"none","devices":[]}"#,
        r#"{"version":1,"config_digest":"none","devices":[],"password":"oops"}"#,
    ] {
        std::fs::write(&args.collection, json).unwrap();
        args.collection_base = collection_head(&config, &store).unwrap();
        assert!(apply(&config, &args).is_err());
        assert_eq!(mapping_bundle::current_name(&store).unwrap(), name);
    }
}

#[test]
fn collection_only_revision_changes_its_base_even_when_mapping_digest_is_identical() {
    let (dir, config) = fixture();
    let mut args = inputs(&config, dir.path());
    apply(&config, &args).unwrap();
    let store = crate::state::store(&config);
    draft(&config, &args.mapping);
    args.collection_base = collection_head(&config, &store).unwrap();
    let stale_base = args.collection_base.clone();
    let mapping_head = mapping_commit::head_digest(&store).unwrap();
    let mut doc = capture(&config, &store).unwrap();
    doc.devices[0].channels[2].enabled = false;
    std::fs::write(&args.collection, serde_json::to_vec(&doc).unwrap()).unwrap();
    apply(&config, &args).unwrap();
    assert_eq!(mapping_commit::head_digest(&store).unwrap(), mapping_head);
    assert_ne!(collection_head(&config, &store).unwrap(), stale_base);
    let name = mapping_bundle::current_name(&store).unwrap();
    assert!(
        apply(&config, &args)
            .unwrap_err()
            .to_string()
            .contains("collection configuration changed")
    );
    assert_eq!(mapping_bundle::current_name(&store).unwrap(), name);
}

#[test]
fn malformed_disabled_channels_security_and_rates_still_use_connector_validation() {
    let (dir, config) = fixture();
    let store = crate::state::store(&config);
    let mut args = inputs(&config, dir.path());
    let original = std::fs::read(&args.collection).unwrap();
    let mut doc: Collection = serde_json::from_slice(&original).unwrap();
    for failure in 0..4 {
        let mut bad = doc.clone();
        match failure {
            0 => bad.devices[0].channels[0].queue_size = Some(0),
            1 => bad.devices[0].channels[0].encoding = "made-up".into(),
            2 => bad.devices[0].id = "unknown-plc".into(),
            _ => {
                let duplicate = bad.devices[0].channels[0].clone();
                bad.devices[0].channels.push(duplicate);
            }
        }
        std::fs::write(&args.collection, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(apply(&config, &args).is_err());
    }
    // Existing acknowledged simulator connection cannot be upgraded to sending
    // a username/password over an insecure transport through a collection edit.
    let text=std::fs::read_to_string(&config).unwrap().replace("identity = { kind = \"anonymous\" }", "identity = { kind = \"username\", user = \"reader\", password_env = \"WORKSPACE_TEST_PASSWORD\" }");
    std::fs::write(&config, text).unwrap();
    doc.config_digest = mapping_commit::digest_of(config_text(&config).unwrap().as_bytes());
    std::fs::write(&args.collection, serde_json::to_vec(&doc).unwrap()).unwrap();
    args.collection_base = collection_head(&config, &store).unwrap();
    let error = apply(&config, &args).unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<kyubi_connectors::opcua::ConfigError>(),
            Some(kyubi_connectors::opcua::ConfigError {
                problem: kyubi_connectors::opcua::Problem::PasswordWithoutSecurity,
                ..
            })
        ),
        "{error:#}"
    );
    assert!(mapping_bundle::current_name(&store).unwrap().is_none());
    let output = dir.path().join("must-not-export.json");
    assert!(export(&config, &output).is_err());
    assert!(!output.exists());
}

#[test]
fn commit_rechecks_collection_base_under_the_same_lock_and_startup_cannot_read_mid_commit() {
    let (dir, config) = fixture();
    let args = inputs(&config, dir.path());
    let store = crate::state::store(&config);
    let old_base = args.collection_base.clone();
    apply(&config, &args).unwrap();
    let held = mapping_bundle::current(&store).unwrap();
    let bytes = std::fs::read(&held.mapping).unwrap();
    let collection = mapping_bundle::read_collection(&store).unwrap().unwrap();
    let change = crate::mapping_history::last(&crate::mapping_history::dir_beside(&store))
        .unwrap()
        .unwrap();
    let name = mapping_bundle::current_name(&store).unwrap();
    let error = mapping_commit::commit_inner(
        &store,
        &bytes,
        None,
        &load(&config).unwrap().edge_id(None).unwrap(),
        change,
        &mapping_commit::head_digest(&store).unwrap(),
        Some(mapping_commit::CollectionCommit {
            config: &config,
            expected: &old_base,
            bytes: &collection,
        }),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("collection configuration changed")
    );
    assert_eq!(mapping_bundle::current_name(&store).unwrap(), name);
    let _lock = crate::mapping_export::lock_destination(&store).unwrap();
    assert!(
        crate::run::prepare_setup(
            &config,
            &RunArgs {
                business_ingress: None,
                edge: None,
                handover_timeout_ms: None
            }
        )
        .is_err()
    );
}

#[test]
fn rules_only_import_also_invalidates_the_open_workspace_base() {
    let (dir, config) = fixture();
    let mut args = inputs(&config, dir.path());
    apply(&config, &args).unwrap();
    let store = crate::state::store(&config);
    draft(&config, &args.mapping);
    args.collection_base = collection_head(&config, &store).unwrap();
    let held = mapping_bundle::current(&store).unwrap();
    let bytes = std::fs::read(held.mapping).unwrap();
    let head = mapping_commit::head_digest(&store).unwrap();
    let change = crate::mapping_history::last(&crate::mapping_history::dir_beside(&store))
        .unwrap()
        .unwrap();
    mapping_commit::commit(
        &store,
        &bytes,
        Some(b"new site rules"),
        &load(&config).unwrap().edge_id(None).unwrap(),
        change,
        &head,
    )
    .unwrap();
    assert_eq!(mapping_commit::head_digest(&store).unwrap(), head);
    assert_ne!(
        collection_head(&config, &store).unwrap(),
        args.collection_base
    );
    assert!(
        apply(&config, &args)
            .unwrap_err()
            .to_string()
            .contains("collection configuration changed")
    );
}

#[test]
fn disabled_catalog_entries_do_not_consume_delivery_queue_budget_but_enabling_them_does() {
    let (dir, config) = fixture();
    let text = std::fs::read_to_string(&config).unwrap().replace(
        "publishing_interval_ms = 1000",
        "publishing_interval_ms = 1000\ndelivery_queue_size = 64",
    );
    std::fs::write(&config, text).unwrap();
    let mut args = inputs(&config, dir.path());
    let mut doc: Collection =
        serde_json::from_slice(&std::fs::read(&args.collection).unwrap()).unwrap();
    doc.devices[0].channels[3].sampling_interval_ms = Some(1);
    doc.devices[0].channels[3].queue_size = Some(200);
    std::fs::write(&args.collection, serde_json::to_vec(&doc).unwrap()).unwrap();
    args.settings_review = Some(
        settings_review_digest(
            &args.collection_base,
            &std::fs::read(&args.collection).unwrap(),
            &std::fs::read(&args.mapping).unwrap(),
        )
        .unwrap(),
    );
    apply(&config, &args).unwrap();
    let store = crate::state::store(&config);
    let name = mapping_bundle::current_name(&store).unwrap();
    doc.devices[0].channels[3].enabled = true;
    args.collection_base = collection_head(&config, &store).unwrap();
    draft(&config, &args.mapping);
    std::fs::write(&args.collection, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(
        apply(&config, &args)
            .unwrap_err()
            .to_string()
            .contains("OPC UA")
    );
    assert_eq!(mapping_bundle::current_name(&store).unwrap(), name);
}
