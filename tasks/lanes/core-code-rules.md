# The core crate follows the code rules from the Rust guidelines audit
Status: DONE (merged 2026-11-17)

Branch: main-work/core-code-rules, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/core-code-rules.md and build it.`

## Brief
Goal: the owner's code rules (2026-11-16, from Microsoft's Pragmatic Rust Guidelines) applied
to crates/kyubi-core, the crate every other crate depends on. No behaviour change.
Covers: crates/kyubi-core and the callers you must touch to keep the workspace building.
Does not cover: `AdapterError` (Box<dyn Error>, used by every package: a later task), other
crates' own internals, any behaviour or wire/log format.
Build on: the audit's findings for kyubi-core: about 40 public functions returning
`Result<_, String>` (adapter.rs, connection_setup.rs, adapter_versions.rs, installed_sources.rs,
fault_control.rs, context_rows.rs ...), `#[allow]` without reasons, no `# Errors` sections,
public types without Debug, the root re-exporting about 100 names that are also reachable
through `pub mod` paths.
Change:
1. Typed errors: each `Result<_, String>` in a public kyubi-core function returns a small error
   type (enum with Display and Error) that keeps any cause (`#[source]`); messages a person
   reads stay word for word, so goldens and tutorials do not change.
2. `#[allow(...)]` becomes `#[expect(..., reason = "...")]`, or goes if no longer needed.
3. Every public type implements Debug (secret-holding types keep their redacting Debug);
   every public fallible function has a `# Errors` section, panicking ones `# Panics`.
4. One public path per item: decide per item between the root re-export and the module path,
   keep one, and update callers.
5. Turn these lints on for kyubi-core only, so it stays clean: missing_debug_implementations,
   clippy::allow_attributes_without_reason, clippy::missing_errors_doc,
   clippy::missing_panics_doc.
What breaks:
- behaviour: every existing test passes unchanged except where a test matched on a String
  error, which now matches the typed error; say each such change in Result.
- hostile/load/month: not applicable (no behaviour change); say so.
Don't: change what any function does, any message text a person sees, the log or wire format,
or AdapterError.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings for the whole
workspace; `cargo test --workspace` (name every test your storage refuses; kyubi-core's own
tests do no file work and must all run).

## Result
Commit: `65a2a1d` (typed errors), `912546e` (expectations), `87aca72` (Debug/docs), `2270d1f` (public paths); this commit enables the lints and records the final checks.
Changed: public String-error APIs now use domain enums with unchanged Display text and retained typed causes; legacy caller text boundaries remain explicit. AdapterError, traffic behavior, wire/log bytes, dependencies and goldens are unchanged.
Changed: obsolete allows removed; remaining test-fixture expectations have reasons. Public concrete types implement Debug; secret Debug stays redacted, and opaque services/parser inputs are not exposed by the new Debug implementations. Public fallible/panicking APIs document their actual failure contracts, including async traits.
Changed: 19 implementation modules are private with their public items at the root; other domains keep their module paths. All workspace callers compile. The four requested lints are denied on kyubi-core only.
Preflight: PASS via `python tools/build_setup.py`; installed Rust 1.99.1 with rustfmt and clippy, pinned file unchanged. Linux; prescribed Docker skip and two build jobs used.
Check: `python tools/build_setup.py -- cargo fmt --check` PASS; `python tools/build_setup.py -- cargo clippy --workspace --all-targets -- -D warnings` PASS.
Check: `RUSTDOCFLAGS="-D warnings" python tools/build_setup.py -- cargo doc -p kyubi-core --no-deps` PASS, including the single public paths.
Check: `python tools/build_setup.py -- cargo test -p kyubi-core` PASS: 233 passed, zero failed/ignored; existing known-answer, codec, property and architecture checks pass; no expected bytes changed. Five new tests check error categories, exact diagnostics, source traversal and redacted Debug.
Check: `python tools/build_setup.py -- cargo test --workspace --no-fail-fast` completed: 1808 passed, 113 failed, 37 pre-existing ignored. 110 failures explicitly report the overlay storage guard; three mask the mapping-history append cause. Every refused test is named below; no guard was bypassed and no test was disabled.
Tutorial: nothing to try; this is a core API/code-rule cleanup with no new user capability.
Load/security/month: no new or changed data/command path, queue, retention policy or execution behavior; the workspace's existing suites ran. No new stress scenario is warranted for this API-only change. Durability/crash checks need the reviewer's laptop.
Problems: this cloud filesystem is overlay. The storage-refused checks below remain for the reviewer on local/block storage; core itself has no storage refusal.

### Existing tests adapted to typed errors

The expected diagnostic text and assertions are unchanged; these assertions now read the typed error's Display text:

- kyubi-core, `adapter_versions::tests::opaque_peer_versions_are_checked_with_an_actionable_cause`.
- kyubi-core, `adapter_versions::tests::added_shapes_are_allowed_but_dropped_shapes_and_undeclared_choices_are_refused`.
- kyubi-core, `device_identity::tests::composite_local_device_and_unit_are_normalized_without_value_echo`.
- kyubi-core, `device_identity::tests::identity_declaration_is_required_and_cannot_reference_secrets_or_unknown_fields`.
- kyubi-core, `device_identity::tests::preferred_address_selection_is_declared_and_inline_credentials_are_refused`.
- kyubi-core, test context_rows: `another_declared_type_and_relationship_roundtrip_without_engine_vocabulary`.
- kyubi-config, test setup: `types_ranges_references_and_redacted_errors_are_shared`.
- kyubi-config, test setup: `endpoint_fields_do_not_accept_inline_credentials_or_secret_query_strings`.
- kyubi-config, `packages::tests::reviewed_data_is_inventory_pinned_and_malformed_text_never_installs`.

The fixture in kyubi-core's `connection_setup::settings_value_tests::optional_blank_values_are_reviewed_but_missing_machine_keys_are_rejected` now implements the typed settings-owner return signatures; its assertions and fixture diagnostics are unchanged. Other test edits only update public imports or remove/replace lint allowances.

### Storage-refused tests for the laptop

Each target below reports UnsafeStorage or the equivalent overlay-filesystem admission diagnostic. Run with `python tools/build_setup.py -- cargo test` followed by the listed Cargo target; the workspace command above runs all targets. Preserve the production storage check.

#### `-p kyubi-bin --bin kyubi`

- `inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`
- `inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links`
- `inspect::tests::corruption_is_reported_without_repair_or_byte_mutation`
- `inspect::tests::generic_business_fields_and_two_source_fixture`
- `inspect::tests::inspection_policy_controls_warm_business_index_pages`
- `inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs`
- `inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances`
- `log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address`
- `log_view::tests::live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail`
- `log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words`
- `log_view::tests::tag_gaps_since_and_json_pick_what_they_say`
- `log_view::tests::verify_prints_records_segments_and_head_and_reports_damage`
- `mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker`
- `mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once`
- `mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once`
- `mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it`
- `mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history`
- `mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import`
- `mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal`
- `mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit`
- `mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent`
- `mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows`
- `mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports`
- `mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is`
- `mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change`
- `mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export`
- `mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed`
- `operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap`
- `operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements`
- `operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable`
- `operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements`
- `operations::tests::unobserved_destination_position_is_not_zero_backlog`
- `replica::tests::local_replica_import_refuses_and_alarms_a_fork`
- `replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head`
- `replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair`
- `run::source_handover::replacing_one_worker_preserves_the_other_and_seals_its_entire_tail`
- `run::tests::an_oversized_record_becomes_a_loss_gap_between_its_neighbours`
- `run::tests::backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back`
- `run_backfill::tests::a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict`
- `run_backfill::tests::a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate`
- `run_backfill::tests::an_outage_is_one_history_job_through_the_first_sealed_good_reading`
- `run_backfill::tests::damaged_membership_scan_never_prunes_from_a_partial_answer`
- `run_backfill::tests::endpoint_scope_excludes_old_disk_and_recent_dedupe_keys`
- `run_backfill::tests::small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold`
- `run_business::tests::business_receipt_waits_for_sync_and_retry_survives_reopen`
- `run_business::tests::native_retained_delivery_uses_existing_writer_and_independent_wal_readback`
- `run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit`
- `run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix`
- `run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval`
- `run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary`
- `run_reload::tests::collection_revision_is_validated_without_mutating_active`
- `run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition`
- `run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle`
- `run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache`
- `run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot`
- `run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence`
- `run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen`
- `workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity`
- `workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`
- `workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision`
- `workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection`
- `workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options`
- `workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config`

#### `-p kyubi-bin --test adapter_packages`

- `installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration`
- `installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime`

#### `-p kyubi-bin --test command_audit`

- `the_existing_cli_reads_and_verifies_the_separate_command_wal`

#### `-p kyubi-bin --test context_schema`

- `company_pack_and_no_pack_work_through_native_mapping_commands`

#### `-p kyubi-bin --test parquet_export`

- `exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file`

#### `-p kyubi-bin --test workspace_cli`

- `ingress_component_file_uses_shared_review_reopen_and_stale_protection`
- `inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal`

#### `-p kyubi-command --test execution`

- `in_flight_claim_survives_real_wal_restart_and_never_reexecutes`
- `kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout`
- `orphan_confirmation_remains_replayable_after_a_second_wal_restart`
- `timed_release_survives_real_wal_restart_without_redispatch`

#### `-p kyubi-config --test workspace_snapshot`

- `captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer`
- `injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused`
- `relocated_reader_rejects_damaged_history_without_mutating_bytes`

#### `-p kyubi-fins --test conformance`

- `fins_package_passes_unchanged_shared_suite`

#### `-p kyubi-gateway --bin kyubi-gateway`

- `observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart`

#### `-p kyubi-gateway --test business_evidence`

- `damage_after_open_is_not_accepted_as_normal_source_evidence`
- `exact_durable_source_is_required_instead_of_a_caller_supplied_payload`

#### `-p kyubi-gateway --test business_worker`

- `supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen`

#### `-p kyubi-gateway --test configuration_input`

- `describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy`

#### `-p kyubi-iec104 --test conformance`

- `iec104_package_passes_unchanged_shared_suite`

#### `-p kyubi-kafka --test conformance`

- `installed_kafka_delivery_contract`

#### `-p kyubi-mqtt --test context_goldens`

- `old_sealed_records_reopen_from_a_real_disposable_wal`

#### `-p kyubi-mqtt --test installed`

- `installed_json_delivery_contract`
- `installed_sparkplug_delivery_contract`

#### `-p kyubi-mqtt --test kokonoe_position`

- `broker_down_never_blocks_or_slows_ingest`

#### `-p kyubi-sink-process --test installed`

- `unregistered_installed_package_delivery_contract`

#### `-p kyubi-source-process --lib`

- `outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery`

#### `-p kyubi-source-process --test session`

- `shared_qualification_requires_a_real_process_outage_and_sealed_recovery`

#### `-p native-bacnet --test conformance`

- `installed_shared_source_contract`

#### `-p native-dnp3 --test conformance`

- `installed_shared_source_contract`

#### `-p native-http-in --test conformance`

- `installed_shared_source_contract`

#### `-p native-influxdb --test conformance`

- `installed_sink_shared_contract`

#### `-p native-melsec-mc --test conformance`

- `installed_shared_source_contract`

#### `-p native-mtconnect --test conformance`

- `installed_shared_source_contract`

#### `-p native-mysql --test conformance`

- `data_profiles_contract`
- `installed_sink_shared_contract`

#### `-p native-postgres --test conformance`

- `data_profiles_contract`
- `installed_sink_shared_contract`

#### `-p native-sqlserver --test conformance`

- `installed_sink_shared_contract`

#### `-p native-telegraf-in --test conformance`

- `installed_shared_source_contract`

#### `-p native-webhook --test conformance`

- `installed_sink_shared_contract`

#### `-p template-sink --test conformance`

- `copied_sink_passes_unchanged_delivery_suite`

#### `-p template-source --test conformance`

- `copied_source_passes_unchanged_suite_and_refuses_incompatible_peer`
- `kill_before_seal_and_restart_after_seal_never_skip_or_repeat`
- `socket_loss_during_read_recovers_through_the_shared_source_contract`
- `socket_loss_during_sealed_receipt_recovers_through_the_shared_source_contract`

### Mapping-history assertions that mask the storage cause

These reach the same `mapping_commit::commit` → `mapping_history::append` WAL admission on overlay, but the UI assertion or `MappingApplyError::Other` exposes only the outer failure. They also need local/block-storage reruns; they are distinct from the explicitly diagnosed list above.

- `-p kyubi-bin --bin kyubi`: `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`
- `-p kyubi-bin --bin kyubi`: `mapping_review::tests::first_import_accepted_and_history_record_matches`
- `-p kyubi-bin --bin kyubi`: `mapping_review::tests::stale_base_refused_when_another_commit_lands`

## Review (2026-11-17, Windows laptop, merged with main)
fmt and workspace clippy pass after three `# Errors` sections the reviewer added for code that
reached main after this branch (HostPolicy::validate, bookmark, checked_head). `cargo test
--workspace` (no Docker) passes. No-Docker smoke: 74 pass; three stress cases fail exactly as
on main: the 20,000-point case loses readings silently on main too (171,691; hole 42), and the
other two hit the stress tool's Windows file lock (hole 43) or the CPU budget (hole 39).
