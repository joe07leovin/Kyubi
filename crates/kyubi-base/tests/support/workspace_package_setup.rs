//! Real process Setup sessions through normal workspace settings/action callbacks.
#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_adapter_contract::connection_setup::{SetupDraft, SetupReport};

fn fixture() -> (tempfile::TempDir, PathBuf, Backend) {
    wired(super::package_tests::installed_fixture())
}

#[test]
fn connection_test_partial_readiness_does_not_wait_for_a_silent_selected_point() {
    let (temporary, config) = super::package_tests::installed_fixture_mode("capabilities-events");
    let mut document: toml::Value =
        toml::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    let mut sources: Vec<kyubi_adapter_contract::installed_sources::InstalledConnection> =
        document["source"].clone().try_into().unwrap();
    for source in &mut sources {
        let mut silent = source.channels[0].clone();
        silent.address = "slow-or-silent-point".into();
        source.channels.push(silent);
        source.policy.readiness = kyubi_adapter_contract::installed_sources::SourceReadiness::Any;
    }
    document["source"] = toml::Value::try_from(sources).unwrap();
    std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
    let provider = Arc::new(crate::credential_tests::provider());
    let build = |config: &Path, edge, policy| {
        let factory = crate::package_factory(config, edge, policy, provider.clone())?;
        Ok(crate::connections::ProbeServices {
            source: factory.clone(),
            browse: factory.clone(),
            setup: factory,
        })
    };
    let candidate = temporary.path().join("readiness.toml");
    crate::connections::command(
        &config,
        &crate::cli::ConnectionsCommand::Export {
            file: candidate.clone(),
        },
        provider.as_ref(),
        &Default::default(),
        build,
    )
    .unwrap();
    let started = std::time::Instant::now();
    crate::connections::command(
        &config,
        &crate::cli::ConnectionsCommand::Test {
            file: candidate,
            trust_runtime: true,
        },
        provider.as_ref(),
        &Default::default(),
        build,
    )
    .unwrap();
    assert!(started.elapsed() < super::package_tests::WAIT);
}
fn wired(
    (temporary, config): (tempfile::TempDir, PathBuf),
) -> (tempfile::TempDir, PathBuf, Backend) {
    let mut backend = Backend::new(&config, Some("fixture-reviewer".into())).unwrap();
    let factory = crate::package_factory(
        &config,
        load_for_edit(&config).unwrap().edge_id(None).unwrap(),
        backend.policy,
        Arc::new(crate::credential_tests::provider()),
    )
    .unwrap();
    backend.browse_factory = Some(factory.clone());
    backend.setup_factory = Some(factory);
    (temporary, config, backend)
}

#[test]
fn package_settings_uncertain_preparation_is_read_back_and_never_automatically_retried() {
    let (_temporary, config, mut backend) = wired(super::package_tests::installed_fixture_mode(
        "capabilities-setup-uncertain",
    ));
    let (draft, _) = backend
        .edit_connection_settings(&DeviceId::new("package-source").unwrap())
        .unwrap();
    let reviewed = backend.review_setup_action(&draft, "prepare").unwrap();
    let error = prepared(&mut backend, &draft, &reviewed.digest).unwrap_err();
    assert!(error.contains("may have completed"), "{error}");
    let material = kyubi_collector::state::dir(&config)
        .join("adapter-data/source-fixture/package-source/fixture-preparation");
    let observed = std::fs::read(&material).unwrap();
    assert_eq!(observed, b"disposable local effect\n");
    assert!(backend.poll_setup_action().is_none());
    assert_eq!(std::fs::read(&material).unwrap(), observed);
    assert!(
        prepared(&mut backend, &draft, &reviewed.digest)
            .unwrap_err()
            .contains("changed")
    );
    assert_eq!(
        std::fs::read(&material).unwrap(),
        observed,
        "Old approval cannot repeat an uncertain effect"
    );
    assert_ne!(
        backend
            .review_setup_action(&draft, "prepare")
            .unwrap()
            .digest,
        reviewed.digest
    );
}

#[test]
fn package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options() {
    let (_temporary, config, mut backend) = fixture();
    backend
        .browse(&DeviceId::new("package-source").unwrap(), None)
        .unwrap();
    let mut discovered = None;
    super::package_tests::wait_until(|| {
        discovered = backend.poll();
        discovered.is_some()
    });
    let draft = discovered.unwrap().unwrap().workspace;
    backend.save(&draft).unwrap();
    let retained = std::fs::read(&backend.path).unwrap();
    let key = SignalKey {
        device: DeviceId::new("package-source").unwrap(),
        address: ChannelAddress::new("opaque:a").unwrap(),
    };
    let mut editor = backend.edit_source_settings(&key).unwrap();
    editor
        .draft
        .values
        .insert("read_option".into(), "changed".into());
    assert!(
        tested(&mut backend, &editor.draft)
            .unwrap_err()
            .contains("pending")
    );
    assert_eq!(std::fs::read(&backend.path).unwrap(), retained);
    backend.reset_setup().unwrap();
    let applied = backend.apply(&draft).unwrap();
    assert!(applied.saved);
    let mut editor = backend.edit_source_settings(&key).unwrap();
    editor
        .draft
        .values
        .insert("read_option".into(), "reviewed-after-apply".into());
    tested(&mut backend, &editor.draft).unwrap();
    let reviewed = backend.review_setup(&editor.draft).unwrap();
    backend
        .confirm_setup(&editor.draft, &reviewed.digest)
        .unwrap();
    drop(backend);
    let mut reopened = Backend::new(&config, None).unwrap();
    let resumed = reopened.resume().unwrap().unwrap();
    assert_eq!(
        resumed.workspace.base().collection_digest,
        collection_head(&config, &kyubi_collector::state::store(&config)).unwrap()
    );
    assert_eq!(
        reopened.collection.source_catalog["package-source"]
            .iter()
            .find(|wire| wire.address == "opaque:a")
            .unwrap()
            .settings,
        editor.draft.values
    );
    assert_eq!(
        resumed.workspace.collection(),
        applied.workspace.collection()
    );
}

#[test]
fn package_settings_policy_guard_runs_inside_shared_lock_before_any_new_commit() {
    let (_temporary, config, _) = kyubi_collector::workspace::catalog::fixture();
    let current = kyubi_collector::settings::load(&config).unwrap();
    let store = kyubi_collector::state::store(&config);
    let mapping = kyubi_mapping_csv::write_mapping(&schema_fixture::schema(), &[]).unwrap();
    let change = kyubi_context_contract::context_audit::MappingChange {
        by: kyubi_core::ActorId::new("fixture-reviewer").unwrap(),
        at: kyubi_collector::log_view::now(),
        file: "fixture-policy-check".into(),
        added: 0,
        changed: 0,
        removed: 0,
        approved: Default::default(),
        provenance: None,
    };
    let error = mapping_commit::commit_inner_checked(
        &schema_fixture::schema(),
        &store,
        &mapping,
        None,
        &load_for_edit(&config).unwrap().edge_id(None).unwrap(),
        change,
        "none",
        None,
        || {
            assert!(
                kyubi_collector::settings::update(
                    &config,
                    current.revision,
                    "security.validity_days",
                    1,
                    Some("fixture-reviewer")
                )
                .is_err(),
                "Policy writers must take the same lock"
            );
            anyhow::bail!("fixture policy check refused")
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("fixture policy check"));
    assert_eq!(kyubi_collector::settings::load(&config).unwrap(), current);
    assert!(mapping_bundle::current_name(&store).unwrap().is_none());
}
fn tested(backend: &mut Backend, draft: &SetupDraft) -> Result<SetupReport, String> {
    backend.start_setup_test(draft)?;
    let mut result = None;
    super::package_tests::wait_until(|| {
        result = backend.poll_setup_test();
        result.is_some()
    });
    result.unwrap()
}
fn prepared(
    backend: &mut Backend,
    draft: &SetupDraft,
    digest: &str,
) -> Result<SetupReport, String> {
    backend.start_setup_action(draft, "prepare", digest)?;
    let mut result = None;
    super::package_tests::wait_until(|| {
        result = backend.poll_setup_action();
        result.is_some()
    });
    result.unwrap()
}

#[test]
fn package_settings_connection_validates_exact_draft_and_commits_audited_revision() {
    let (_temporary, config, mut backend) = fixture();
    let before = load_for_edit(&config).unwrap().installed;
    let (mut draft, immutable) = backend
        .edit_connection_settings(&DeviceId::new("package-source").unwrap())
        .unwrap();
    assert!(
        immutable.is_empty(),
        "Host identity is outside the package's editable values"
    );
    assert!(
        backend.setup_adapters().unwrap()[0]
            .label
            .contains("package-source")
    );
    draft
        .values
        .insert("endpoint".into(), "fixture://reviewed".into());
    assert!(backend.review_setup(&draft).is_err());
    let report = tested(&mut backend, &draft).unwrap();
    assert!(report.summary.contains("Fixture validation"));
    let review = backend.review_setup(&draft).unwrap();
    assert!(!review.report.summary.contains("stored"));
    let mut changed = draft.clone();
    changed
        .values
        .insert("endpoint".into(), "fixture://unreviewed".into());
    assert!(backend.confirm_setup(&changed, &review.digest).is_err());
    assert_eq!(load_for_edit(&config).unwrap().installed, before);
    assert!(
        backend
            .confirm_setup(&draft, &review.digest)
            .unwrap()
            .starts_with("Settings stored.")
    );
    let after = load_for_edit(&config).unwrap();
    assert_eq!(after.installed.connections[0].settings, draft);
    assert_eq!(
        after.installed.connections[0].channels,
        before.connections[0].channels
    );
    assert_eq!(after.installed.connections[1], before.connections[1]);
    assert_eq!(after.installed.runtimes, before.runtimes);
    mapping_commit::verify_active(&kyubi_collector::state::store(&config)).unwrap();
    assert!(
        kyubi_collector::mapping_history::last(&kyubi_collector::mapping_history::dir_beside(
            &kyubi_collector::state::store(&config)
        ))
        .unwrap()
        .is_some()
    );
    assert!(!after.log_dir().exists());
}

#[test]
fn package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection() {
    let (_temporary, config, mut backend) = fixture();
    let before = load_for_edit(&config).unwrap().installed;
    let key = SignalKey {
        device: DeviceId::new("disabled-source").unwrap(),
        address: ChannelAddress::new("opaque:a").unwrap(),
    };
    let mut editor = backend.edit_source_settings(&key).unwrap();
    assert_eq!(editor.adapter.id, "source-fixture-channel");
    assert!(
        editor
            .context
            .details
            .iter()
            .any(|(_, value)| value == "opaque:a")
    );
    editor
        .draft
        .values
        .insert("read_option".into(), "reviewed-channel-option".into());
    assert!(
        backend
            .review_setup_action(&editor.draft, "prepare")
            .is_err()
    );
    tested(&mut backend, &editor.draft).unwrap();
    let review = backend.review_setup(&editor.draft).unwrap();
    backend
        .confirm_setup(&editor.draft, &review.digest)
        .unwrap();
    let after = load_for_edit(&config).unwrap();
    assert!(!after.installed.connections[1].enabled);
    assert_eq!(after.installed.connections[0], before.connections[0]);
    assert_eq!(
        after.installed.connections[1].channels[0].settings,
        editor.draft.values
    );
    let retained = capture(&config, &kyubi_collector::state::store(&config)).unwrap();
    assert_eq!(
        retained.source_catalog["disabled-source"][0].settings,
        editor.draft.values
    );
    assert_eq!(sources(&after).len(), 1);
    mapping_commit::verify_active(&kyubi_collector::state::store(&config)).unwrap();
}

#[test]
fn package_settings_preparation_binds_owner_and_values_and_requires_fresh_validation() {
    let (_temporary, config, mut backend) = fixture();
    let opening = collection_head(&config, &kyubi_collector::state::store(&config)).unwrap();
    let (draft, _) = backend
        .edit_connection_settings(&DeviceId::new("package-source").unwrap())
        .unwrap();
    let review = backend.review_setup_action(&draft, "prepare").unwrap();
    let mut changed = draft.clone();
    changed
        .values
        .insert("endpoint".into(), "fixture://changed-proposal".into());
    assert!(
        prepared(&mut backend, &changed, &review.digest)
            .unwrap_err()
            .contains("changed")
    );
    let (other, _) = backend
        .edit_connection_settings(&DeviceId::new("disabled-source").unwrap())
        .unwrap();
    assert!(
        prepared(&mut backend, &other, &review.digest)
            .unwrap_err()
            .contains("changed")
    );
    let reviewed = backend.review_setup_action(&other, "prepare").unwrap();
    assert!(
        prepared(&mut backend, &other, &reviewed.digest)
            .unwrap()
            .summary
            .contains("confirmed")
    );
    assert!(
        backend
            .review_setup(&other)
            .unwrap_err()
            .contains("Validate")
    );
    tested(&mut backend, &other).unwrap();
    assert!(
        backend
            .review_setup(&other)
            .unwrap_err()
            .contains("No settings changed")
    );
    assert_eq!(
        collection_head(&config, &kyubi_collector::state::store(&config)).unwrap(),
        opening,
        "Preparation is not a configuration commit"
    );
}

#[test]
fn package_settings_stale_policy_base_and_unknown_fields_cannot_store_or_disclose_values() {
    for mutation in ["policy", "base", "fields"] {
        let (_temporary, config, mut backend) = fixture();
        let (mut draft, _) = backend
            .edit_connection_settings(&DeviceId::new("package-source").unwrap())
            .unwrap();
        draft
            .values
            .insert("endpoint".into(), "fixture://proposed".into());
        tested(&mut backend, &draft).unwrap();
        let review = backend.review_setup(&draft).unwrap();
        let before = mapping_bundle::current_name(&kyubi_collector::state::store(&config)).unwrap();
        match mutation {
            "policy" => {
                let current = kyubi_collector::settings::load(&config).unwrap();
                kyubi_collector::settings::update(
                    &config,
                    current.revision,
                    "security.validity_days",
                    1,
                    Some("fixture-reviewer"),
                )
                .unwrap();
            }
            "base" => {
                let text = std::fs::read_to_string(&config).unwrap();
                std::fs::write(&config, text + "\n# changed after validation\n").unwrap();
            }
            "fields" => {
                draft
                    .values
                    .insert("undeclared".into(), "fixture-sensitive-value".into());
            }
            _ => unreachable!(),
        }
        let error = backend.confirm_setup(&draft, &review.digest).unwrap_err();
        assert!(!error.contains("fixture-sensitive-value"));
        assert_eq!(
            mapping_bundle::current_name(&kyubi_collector::state::store(&config)).unwrap(),
            before
        );
    }
}

#[test]
fn package_new_connection_uses_pinned_form_owned_session_and_existing_transaction() {
    let (_temporary, config, mut backend) = fixture();
    let old = load_for_edit(&config).unwrap().installed;
    let schema = backend
        .setup_adapters()
        .unwrap()
        .into_iter()
        .find(|schema| schema.label.contains("Fixture"))
        .unwrap();
    let mut draft = schema.initial_draft().unwrap();
    draft
        .values
        .insert("connection_id".into(), "additional-source".into());
    draft
        .values
        .insert("setting_endpoint".into(), "fixture://new".into());
    assert!(backend.review_setup(&draft).is_err());
    let validation = tested(&mut backend, &draft).unwrap();
    assert!(validation.summary.contains("Fixture validation"));
    let reviewed = backend.review_setup(&draft).unwrap();
    let mut changed = draft.clone();
    changed
        .values
        .insert("connection_id".into(), "retargeted".into());
    assert!(backend.confirm_setup(&changed, &reviewed.digest).is_err());
    backend.confirm_setup(&draft, &reviewed.digest).unwrap();
    let stored = load_for_edit(&config).unwrap().installed;
    assert_eq!(
        &stored.connections[..old.connections.len()],
        &old.connections
    );
    let added = stored.connections.last().unwrap();
    assert_eq!(added.id, "additional-source");
    assert_eq!(added.settings.adapter, "source-fixture");
    assert_eq!(
        added.settings.values,
        [("endpoint".into(), "fixture://new".into())].into()
    );
    assert!(added.channels.is_empty());
    assert!(
        backend
            .connections()
            .iter()
            .any(|connection| connection.id.as_str() == "additional-source")
    );
    mapping_commit::verify_active(&kyubi_collector::state::store(&config)).unwrap();
    assert!(!load_for_edit(&config).unwrap().log_dir().exists());
}

#[test]
fn package_new_connection_preparation_uses_declared_action_and_binds_identity() {
    let (_temporary, config, mut backend) = fixture();
    let schema = backend.setup_adapters().unwrap().remove(0);
    let mut draft = schema.initial_draft().unwrap();
    draft
        .values
        .insert("connection_id".into(), "prepared-source".into());
    draft
        .values
        .insert("setting_endpoint".into(), "fixture://new".into());
    let reviewed = backend.review_setup_action(&draft, "prepare").unwrap();
    let mut changed = draft.clone();
    changed
        .values
        .insert("connection_id".into(), "another-source".into());
    assert!(prepared(&mut backend, &changed, &reviewed.digest).is_err());
    backend.reset_setup().unwrap();
    prepared(&mut backend, &draft, &reviewed.digest).unwrap();
    assert!(
        !load_for_edit(&config)
            .unwrap()
            .installed
            .connections
            .iter()
            .any(|source| source.id == "prepared-source")
    );
    assert!(backend.review_setup(&draft).is_err());
    tested(&mut backend, &draft).unwrap();
    let reviewed = backend.review_setup(&draft).unwrap();
    backend.confirm_setup(&draft, &reviewed.digest).unwrap();
}

#[test]
fn package_metadata_file_prefills_owned_fields_without_inventing_connection_identity() {
    use kyubi_adapter_contract::adapter::PackageRepository as _;
    let (_temporary, config, mut backend) = fixture();
    let policy = backend.policy;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(&config),
        policy.packages,
    )
    .unwrap();
    let package = repository.installed().unwrap().remove(0);
    let declaration = kyubi_config::setup::installed_declaration(
        package.manifest.setup,
        policy.runtime.runtime_input_max_bytes,
    )
    .unwrap();
    let mut file = kyubi_config::setup::DraftDocument::new(&declaration).unwrap();
    file.draft
        .values
        .insert("endpoint".into(), "fixture://prefilled".into());
    let path = config.with_file_name("prefilled.toml");
    std::fs::write(
        &path,
        file.encode(policy.runtime.runtime_input_max_bytes).unwrap(),
    )
    .unwrap();
    let registry =
        crate::commands::workspace_ui::registered(&config, policy.runtime.runtime_input_max_bytes)
            .unwrap();
    let mut draft = crate::commands::workspace_ui::load_registered(
        &config,
        &path,
        &registry,
        policy.runtime.runtime_input_max_bytes,
    )
    .unwrap();
    assert_eq!(draft.values["setting_endpoint"], "fixture://prefilled");
    assert!(draft.values["connection_id"].is_empty());
    assert!(tested(&mut backend, &draft).is_err());
    draft
        .values
        .insert("connection_id".into(), "prefilled-source".into());
    tested(&mut backend, &draft).unwrap();
    assert!(
        !load_for_edit(&config)
            .unwrap()
            .installed
            .connections
            .iter()
            .any(|source| source.id == "prefilled-source")
    );
}

use crate::schema_fixture;
