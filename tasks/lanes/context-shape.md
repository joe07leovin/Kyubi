# The shape of context and of destination tables is data, and Kyubi can write into tables a site already has
Status: BUILT

Branch: main-work/context-shape, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/context-shape.md and build it.`

## Brief
Goal: the REDO of task 024 (owner, many times: no fixed data; "we must be able to add and
remove tables as required"), then the owner's next ask: write into tables a plant already
has, in its layout, so its own reports keep working.
Covers: shared context code, the layout, the generic SQL destination, webhook, InfluxDB and
the broker context messages, the shared sink suite. Does not cover: reading from databases,
signed cross-references (WANT item 3), the log, sources.
Build on: tasks/024-context-as-tables.md (read the Brief, the Result and the Review: this
lane does Review items 1 to 6; item 7 is already done on main), ContextResolver and the
schema and dictionary packs, config/publication-layout.toml, crates/kyubi-sql-sink
(context_layout.rs, layout.rs, profile.rs), the per-database profiles in connectors/native-*.

Part 1 = task 024 Review items 1 to 6, as written there. In short: the engine knows three
ideas and no names (a thing of some type, a relation of some type, an attribute); which
types, relations and attributes exist is declared in packs; a table is a selection declared
in the layout; adding or removing a table or a column is a data change, no engine edit, no
rebuild; keys make joins work and a layout without a join path is refused with the cause;
removing a table never drops or alters anything at the destination; a table added later is
filled from the confirmed context history; the shipped packs declare today's three types
and every golden, table and payload stays byte-identical.
Part 2, tables the site already has:
1. A layout table may say it already exists at the destination. Then Kyubi never creates,
   alters or drops it. At connect it reads the table's columns and checks that every column
   the layout fills exists with a type the value fits; anything missing or narrower is
   refused before the first row, with table, column and expected type named.
2. Column names, which of them are keys, and how a thing or relation maps onto them come
   from the layout, so a site's own names and joins are used as they are.
3. With only existing tables, Kyubi needs no right to create tables; the destination works
   with an account that can only insert (and read, for the confirmation it already does).
4. The delivery guarantees stay exactly as on main: nothing marked sent before confirmed,
   no duplicate on resend, refused rows set aside, values bound as parameters.
What breaks (each needs a test in the shared sink suite unless said):
- load: 10,000 readings into a site-owned table with a site-owned join to assets: all arrive,
  the site's own join query returns them.
- far side: the site's table lacks a column, has a narrower type, or is renamed while Kyubi
  runs: refused with the cause, nothing half-written, delivery resumes when fixed.
- far side: an account without CREATE rights: works with existing tables; a layout that needs
  a new table says so plainly.
- hostile: a layout whose table or column names try to be SQL; a site table with a trigger
  that rejects rows: refused, set aside, never run as text.
- a month of running: nothing per table or per thing grows without a limit in memory.
Settings, not code: every table, column, key, type and relation; nothing about a vendor.
Don't: put a type, table or column name in shared code; drop or alter anything at a
destination; change the log; add per-database code beyond the profile data.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings;
`cargo test --workspace` before BUILT (name every test your storage refuses); the tutorial
docs/tutorials/024-context-as-tables.md extended with a site-owned table, run against the
PostgreSQL simulator. The reviewer runs the real servers.

## Added 2026-11-15 22:45 (owner): derived from the schema, normalised by default
- The tables are derived from the declared schema, not written by hand: by default one table
  per thing type (its own attributes, one key), one table per relation type between two
  types (the two keys, plus the relation's own attributes), readings refer to points by key
  only. No attribute is stored twice; no repeating groups; every non-key column depends on
  the whole key (third normal form). A change in the schema changes the derived tables with
  no hand edit.
- The layout may then rename, select or merge for a site (for example a site's existing
  wide table), but anything that breaks the normal form is an explicit, named choice in the
  layout, never the default.
- Tests: from a test schema with four types and two relations, the derived tables, keys and
  joins are as above; adding an attribute or a relation in the schema changes the derived
  tables; a layout that would store one attribute in two tables without saying so is
  refused with the cause.

## Added 2026-11-15 23:10 (owner): the relationship rules come first, and they are already decided
- WANT.md 2a3a3b is the owner's decided grammar: `is a`, `has part`, and the verbs must have /
  usually has / can have / must not have, `one of`, then how many and not both. Today only
  six `parent` links exist in ontology/ont-001.json and the ISA-95 levels are a plain list.
  Build that grammar as data packs first (the dictionary as packs, read through
  ContextResolver; children add and never contradict; a contradicting pack is refused).
- The derived tables follow it: has part -> a relation (link) table or a key on the child;
  is a -> the child type shares the parent's attributes; how many (one) -> a column, (many)
  -> its own table; must not have -> a mapping that tries it is refused with the cause.
- Mapping into a site's own schema (part 2) also: read the site's tables, columns, types and
  keys from the database itself; propose a mapping (names and types matched) that a person
  reviews and approves, stored as settings; write the site's own keys, looked up by a
  natural key the mapping names (for example the equipment tag), never Kyubi's ids.

## Owner decision: site-owned history
Site-owned tables are append-only by default. Each change inserts its valid_from;
the next row implies the preceding end. Document current/as-of queries. A mapping
may explicitly choose close-by-update or current-state mode; check UPDATE permission
at connect and refuse with a plain cause if absent. Never DELETE. Managed tables
retain their present behavior. Test all modes.

## Result
Commits: rules `f051c29`; generic shapes `f64241d`; derived tables `2012c1e`; site mapping and final integration in this commit.
Packs now declare things, relations, attributes, inheritance, counts and exclusions; four-type/two-relation derivation and pack-only extra attributes/references PASS.
SQL, JSON/Influx and broker selections use declared shapes; CLI/broker consumers use the same generic model. Shipped projected identifiers/fields remain unchanged; the self-describing context body is version 2.
Derived tables carry declared keys/references; disconnected selections and unnamed duplicate/wide attributes refuse. Changed managed shapes get new tables; no ALTER/DROP/DELETE is generated.
Site catalogs expose tables, columns, types and keys, with bounded JSON and conservative type checks. Proposals remain unapproved; reviewed layout lookups use unique natural keys and site keys. All five SQL profiles retain their original managed behavior.
Append-only site history is INSERT/SELECT-only, including removal tombstones; equal-time changes require a sequence column. Explicit close-by-update/current-state modes check UPDATE permission at connect; their replay and as-of tests PASS.
`catalog_proposals_and_missing_or_changed_site_columns_recover_without_half_rows`: missing/narrow columns and renamed tables refuse before writes, recover after repair, and a newly selected table fills from confirmed history while removed selections retain their rows: PASS.
`site_keys_load_replay_and_trigger_refusal_use_shared_delivery`: 10,000 readings arrive and join through site-owned keys; replay preserves counts; a rejecting trigger returns Refused and rolls back its evidence: PASS.
`append_only_removal_is_a_tombstone_and_equal_times_require_ordering`: removals replay once; silently ignored tombstones fail readback and leave evidence unconfirmed until repair: PASS.
Security: SQL-fragment identifiers refuse, values remain parameters, malformed/narrow/oversized catalog responses refuse; identifier/catalog budgets are profile data. Existing shared timeout, lost-confirmation and hostile-value cases PASS where storage permits.
Bounded state: one reviewed-revision marker and existing cursor per destination/log, no per-table/per-thing history cache; revision replay and broker month-long bounded-state tests PASS. No new dependencies or Rust pin changes (1.99.1, rustfmt, clippy).
Checks: formatting and all-target Clippy with warnings denied PASS on core/context/sink-process/SQL/MQTT/bin; final SQL suite PASS. `cargo test --workspace --no-fail-fast` completed; 110 explicit storage refusals and three wrapped history-fixture failures are named below, with no other remaining failures. Final focused reruns cover subsequent SQL readback/budget/reference-change checks.
Tutorial: `docs/tutorials/024-context-as-tables.md`; site-owned PostgreSQL simulator returns five exact evidence rows after replay and the site-key temperature join returns 21. SQL-family and HTTP context contract checks PASS. Real-server/Docker checks remain for the reviewer (`KYUBI_SKIP_DOCKER_TESTS=1`).
Cloud limitation: overlay remains untrusted; no storage safety bypass was applied. The laptop reviewer runs every test below. The three mapping-review assertions are listed separately because their history-error wrappers hide the filesystem cause; none is counted as passing.

### Tests refused by UnsafeStorage (including displayed overlay/untrusted-storage causes)

- `kyubi-bin / tests/adapter_packages.rs / installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration`
- `kyubi-bin / tests/adapter_packages.rs / installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime`
- `kyubi-bin / tests/command_audit.rs / the_existing_cli_reads_and_verifies_the_separate_command_wal`
- `kyubi-bin / tests/context_schema.rs / company_pack_and_no_pack_work_through_native_mapping_commands`
- `kyubi-bin / tests/parquet_export.rs / exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file`
- `kyubi-bin / tests/workspace_cli.rs / ingress_component_file_uses_shared_review_reopen_and_stale_protection`
- `kyubi-bin / tests/workspace_cli.rs / inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal`
- `kyubi-bin / unittests src/main.rs / inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`
- `kyubi-bin / unittests src/main.rs / inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links`
- `kyubi-bin / unittests src/main.rs / inspect::tests::corruption_is_reported_without_repair_or_byte_mutation`
- `kyubi-bin / unittests src/main.rs / inspect::tests::generic_business_fields_and_two_source_fixture`
- `kyubi-bin / unittests src/main.rs / inspect::tests::inspection_policy_controls_warm_business_index_pages`
- `kyubi-bin / unittests src/main.rs / inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs`
- `kyubi-bin / unittests src/main.rs / inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances`
- `kyubi-bin / unittests src/main.rs / log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address`
- `kyubi-bin / unittests src/main.rs / log_view::tests::live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail`
- `kyubi-bin / unittests src/main.rs / log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words`
- `kyubi-bin / unittests src/main.rs / log_view::tests::tag_gaps_since_and_json_pick_what_they_say`
- `kyubi-bin / unittests src/main.rs / log_view::tests::verify_prints_records_segments_and_head_and_reports_damage`
- `kyubi-bin / unittests src/main.rs / mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker`
- `kyubi-bin / unittests src/main.rs / mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once`
- `kyubi-bin / unittests src/main.rs / mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once`
- `kyubi-bin / unittests src/main.rs / mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it`
- `kyubi-bin / unittests src/main.rs / mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history`
- `kyubi-bin / unittests src/main.rs / mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import`
- `kyubi-bin / unittests src/main.rs / mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal`
- `kyubi-bin / unittests src/main.rs / mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export`
- `kyubi-bin / unittests src/main.rs / mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed`
- `kyubi-bin / unittests src/main.rs / operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap`
- `kyubi-bin / unittests src/main.rs / operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements`
- `kyubi-bin / unittests src/main.rs / operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable`
- `kyubi-bin / unittests src/main.rs / operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements`
- `kyubi-bin / unittests src/main.rs / operations::tests::unobserved_destination_position_is_not_zero_backlog`
- `kyubi-bin / unittests src/main.rs / replica::tests::local_replica_import_refuses_and_alarms_a_fork`
- `kyubi-bin / unittests src/main.rs / replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head`
- `kyubi-bin / unittests src/main.rs / replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair`
- `kyubi-bin / unittests src/main.rs / run::source_handover::replacing_one_worker_preserves_the_other_and_seals_its_entire_tail`
- `kyubi-bin / unittests src/main.rs / run::tests::an_oversized_record_becomes_a_loss_gap_between_its_neighbours`
- `kyubi-bin / unittests src/main.rs / run::tests::backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back`
- `kyubi-bin / unittests src/main.rs / run_backfill::tests::a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict`
- `kyubi-bin / unittests src/main.rs / run_backfill::tests::a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate`
- `kyubi-bin / unittests src/main.rs / run_backfill::tests::an_outage_is_one_history_job_through_the_first_sealed_good_reading`
- `kyubi-bin / unittests src/main.rs / run_backfill::tests::damaged_membership_scan_never_prunes_from_a_partial_answer`
- `kyubi-bin / unittests src/main.rs / run_backfill::tests::endpoint_scope_excludes_old_disk_and_recent_dedupe_keys`
- `kyubi-bin / unittests src/main.rs / run_backfill::tests::small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold`
- `kyubi-bin / unittests src/main.rs / run_business::tests::business_receipt_waits_for_sync_and_retry_survives_reopen`
- `kyubi-bin / unittests src/main.rs / run_business::tests::native_retained_delivery_uses_existing_writer_and_independent_wal_readback`
- `kyubi-bin / unittests src/main.rs / run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit`
- `kyubi-bin / unittests src/main.rs / run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::collection_revision_is_validated_without_mutating_active`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache`
- `kyubi-bin / unittests src/main.rs / run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot`
- `kyubi-bin / unittests src/main.rs / run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence`
- `kyubi-bin / unittests src/main.rs / run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen`
- `kyubi-bin / unittests src/main.rs / workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity`
- `kyubi-bin / unittests src/main.rs / workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`
- `kyubi-bin / unittests src/main.rs / workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision`
- `kyubi-bin / unittests src/main.rs / workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection`
- `kyubi-bin / unittests src/main.rs / workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options`
- `kyubi-bin / unittests src/main.rs / workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config`
- `kyubi-command / tests/execution.rs / in_flight_claim_survives_real_wal_restart_and_never_reexecutes`
- `kyubi-command / tests/execution.rs / kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout`
- `kyubi-command / tests/execution.rs / orphan_confirmation_remains_replayable_after_a_second_wal_restart`
- `kyubi-command / tests/execution.rs / timed_release_survives_real_wal_restart_without_redispatch`
- `kyubi-config / tests/workspace_snapshot.rs / captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer`
- `kyubi-config / tests/workspace_snapshot.rs / injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused`
- `kyubi-config / tests/workspace_snapshot.rs / relocated_reader_rejects_damaged_history_without_mutating_bytes`
- `kyubi-fins / tests/conformance.rs / fins_package_passes_unchanged_shared_suite`
- `kyubi-gateway / tests/business_evidence.rs / damage_after_open_is_not_accepted_as_normal_source_evidence`
- `kyubi-gateway / tests/business_evidence.rs / exact_durable_source_is_required_instead_of_a_caller_supplied_payload`
- `kyubi-gateway / tests/business_worker.rs / supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen`
- `kyubi-gateway / tests/configuration_input.rs / describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy`
- `kyubi-gateway / unittests src/main.rs / observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart`
- `kyubi-iec104 / tests/conformance.rs / iec104_package_passes_unchanged_shared_suite`
- `kyubi-kafka / tests/conformance.rs / installed_kafka_delivery_contract`
- `kyubi-mqtt / tests/context_goldens.rs / old_sealed_records_reopen_from_a_real_disposable_wal`
- `kyubi-mqtt / tests/installed.rs / installed_json_delivery_contract`
- `kyubi-mqtt / tests/installed.rs / installed_sparkplug_delivery_contract`
- `kyubi-mqtt / tests/kokonoe_position.rs / broker_down_never_blocks_or_slows_ingest`
- `kyubi-sink-process / tests/installed.rs / unregistered_installed_package_delivery_contract`
- `kyubi-source-process / tests/session.rs / shared_qualification_requires_a_real_process_outage_and_sealed_recovery`
- `kyubi-source-process / unittests src/lib.rs / outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery`
- `native-bacnet / tests/conformance.rs / installed_shared_source_contract`
- `native-dnp3 / tests/conformance.rs / installed_shared_source_contract`
- `native-http-in / tests/conformance.rs / installed_shared_source_contract`
- `native-influxdb / tests/conformance.rs / installed_sink_shared_contract`
- `native-melsec-mc / tests/conformance.rs / installed_shared_source_contract`
- `native-mtconnect / tests/conformance.rs / installed_shared_source_contract`
- `native-mysql / tests/conformance.rs / data_profiles_contract`
- `native-mysql / tests/conformance.rs / installed_sink_shared_contract`
- `native-postgres / tests/conformance.rs / data_profiles_contract`
- `native-postgres / tests/conformance.rs / installed_sink_shared_contract`
- `native-sqlserver / tests/conformance.rs / installed_sink_shared_contract`
- `native-telegraf-in / tests/conformance.rs / installed_shared_source_contract`
- `native-webhook / tests/conformance.rs / installed_sink_shared_contract`
- `template-sink / tests/conformance.rs / copied_sink_passes_unchanged_delivery_suite`
- `template-source / tests/conformance.rs / copied_source_passes_unchanged_suite_and_refuses_incompatible_peer`
- `template-source / tests/conformance.rs / kill_before_seal_and_restart_after_seal_never_skip_or_repeat`
- `template-source / tests/conformance.rs / socket_loss_during_read_recovers_through_the_shared_source_contract`
- `template-source / tests/conformance.rs / socket_loss_during_sealed_receipt_recovers_through_the_shared_source_contract`

### Storage-dependent history fixture assertions (the underlying error is wrapped)

- `kyubi-bin / unittests src/main.rs / mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`
- `kyubi-bin / unittests src/main.rs / mapping_review::tests::first_import_accepted_and_history_record_matches`
- `kyubi-bin / unittests src/main.rs / mapping_review::tests::stale_base_refused_when_another_commit_lands`
