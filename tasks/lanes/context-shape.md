# The shape of context and of destination tables is data, and Kyubi can write into tables a site already has
Status: BRIEF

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
Derived tables checkpoint: four things/two relations derive attributes, keys and joins;
adding schema members changes selections; duplicate attributes require a named choice.
Dictionary inheritance/single/many rules now expand declared shapes. Managed shape changes
use new named tables, with no ALTER/DROP. DDL preparation precedes row transactions.
Core context and SQL suites PASS; touched-crate Clippy PASS. Natural-key lookup and catalog
proposal foundations included; site simulator/load/failure gates still in progress.
Generic shapes: removed the fixed entity enumeration and Asset/Part/Point structs.
Captured declarations and generic confirmed things/relations now drive SQL, JSON/Influx
and broker selections. Shipped declarations keep projected fields and identifiers.
Context representation is version 2; storage/sealing machinery and safety are unchanged.
Reviewed data revisions reset the existing bounded delivery cursor; context replay fills
new selections even when the sealed evidence was already confirmed. One revision marker
per destination/log; no per-table cursor. Type/reference/cycle/duplicate checks are generic.
Core/context suites, generic roundtrip (fourth type/extra attribute/link), broker selections,
revision cursor and SQL history tests PASS; affected all-target Clippy and fmt PASS.
Additional cloud storage refusal: `unregistered_installed_package_delivery_contract`
(kyubi-sink-process/tests/installed.rs), Open(UnsafeStorage, overlay); laptop reviewer runs it.
Rules part: pack-defined member counts and exclusions; inherited relationship assertions
are exposed through ContextResolver. Contradicting inherited counts/exclusions are refused
with source sentences; prohibited confirmed mappings are refused before projection.
Checks: core/context suites PASS; dictionary fixtures 19 PASS; formatting and touched-crate
Clippy with warnings denied PASS. No dependency or Rust pin changes.
Tutorial: initial dictionary fixture in docs/tutorials/024-context-as-tables.md exercised.
Remaining: generic shapes, derived tables, existing-table mapping, simulator tutorial,
shared sink failure/load/security cases and full-workspace gate. Not BUILT.

Checkpoint (not a completed part): SQL history modes and PostgreSQL catalog validation are
implemented locally. SQL tests: 23 unit and 4 integration PASS; touched-crate Clippy PASS.
The independent SQL test exercises append-only and close-by-update as-of joins and current-state
replay. Catalog checks refuse missing/incompatible columns before statements; update modes
refuse missing UPDATE permission. No DELETE is generated. Own tables retain the old behavior.
The owner's decision and current/as-of query examples are recorded in the tutorial.
Still incomplete: generic shapes and derived tables; catalog key discovery, reviewed mapping
proposals and natural-key lookup; all-database profiles; append-only removal/tie semantics;
shared-suite load/failure/security coverage and PostgreSQL simulator tutorial for site tables.
This checkpoint is committed separately; full SQL mapping remains in progress.

Cloud verification limitation (owner: not a blocker): no trusted filesystem is mounted for real WAL-backed tests. Both
/workspace and /tmp are overlay. The workspace gate failed in kyubi-bin (66 failures),
then stopped; later package tests were not executed by that command. The focused test
run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition
was repeated directly from the workspace-built test binary and failed again with
Open(UnsafeStorage { filesystem: "overlay" }). No WAL safety bypass was applied.
The laptop reviewer runs these tests. Preserve storage refusal; continue implementation here.

Tests explicitly refused by storage in this run:
- `inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links`
- `inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`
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
- `mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once`
- `mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once`
- `mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it`
- `mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker`
- `mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal`
- `mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit`
- `mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import`
- `mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history`
- `mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent`
- `mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows`
- `mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports`
- `mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is`
- `mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed`
- `mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change`
- `operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements`
- `operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap`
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
- `mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export`
- `run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval`
- `run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary`
- `run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition`
- `run_reload::tests::collection_revision_is_validated_without_mutating_active`
- `run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle`
- `run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix`
- `run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit`
- `run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache`
- `run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence`
- `run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen`
- `run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot`
- `workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision`
- `workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`
- `workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options`
- `workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity`
- `workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection`
- `workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config`

Other failures in the same binary (not classified as explicit storage refusals):
- `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`
- `mapping_review::tests::first_import_accepted_and_history_record_matches`
- `mapping_review::tests::stale_base_refused_when_another_commit_lands`
