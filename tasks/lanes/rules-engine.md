# Rules engine, piece 1A0: the frozen contracts
Status: BUILT (piece 1A0, Review 1 fixes)

Branch: main-work/rules-engine, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-engine.md, then build piece 1A0.`

## Brief
Goal: WANT 2b. Build piece 1A0 of docs/designs/rules-engine.md (specification v1.4, section
16): contracts only, so every later piece adds and nothing that is hashed or stored changes.
That page is the design; where this brief and the page differ, the page wins; say so in Result.
Two crates (owner 2026-11-17): kyubi-rules-lang (schema, parser, checker, units, text view) and
kyubi-rules-engine (runtime, from 1A1); 1A0 creates kyubi-rules-lang and the core contracts.
Covers: log kinds rules (5) and definitions (6); the f64 and Value encodings; every record
of section 8 with its field table and known-answer bytes; site id, window key and the identity
functions of section 4.8; the rule, binding and settings JSON Schemas (2.1, 2.2, 2.3a) with
every reserved key of the 2.1 table refused "not in this version"; canonical YAML and the text
view round-trip (2.5); the rules pack (units keyed by UCUM, attribute units, kind values, state maps; 4.12) in its
own folder, no context change; `site.toml` with the site id and the folders of
logs 5 and 6 (4.8, 9); the `rules` destination capability, label `rules-records`, version `1` (9); the CEL crate confirmed by the dependency scan and a
determinism test (14), or the fallback named. Nothing is written to the raw log. Records 18 to 30 and the new
encodings go in kyubi-core (section 8 says why); the schemas, parser and checker in the new
crate kyubi-rules-lang. Section 18 lists open points for later pieces: do not build them.
Does not cover: the evaluator (1A1), delivery and examples (1A2), 1B, 1C, pieces 2 to 5.
Build on: kyubi-core record.rs, log.rs, gap.rs, reading.rs, the canonical hash encoding (ADR
0002), the `context` capability gate in kyubi-sink-process, kyubi-context mapping (uom_ucum).
What breaks (each needs a test):
- encoding: every record round-trips and matches its known-answer bytes; NaN, infinity and -0
  behave as section 8 says; over-long ids are refused.
- logs: a box with logs 5 and 6 and `site.toml` still starts an older binary on its raw log; a
  package without the `rules` capability never receives a rules-log record.
- keys: two boxes of one site, a thing named `*`, a draft and the live rule, and a binding edit
  each give the keys section 4.8 says (no collision, no split).
- schema: every example in the page validates; unknown keys, YAML traps, reserved keys, bad
  quantity literals, actions on a value rule and unknown UCUM codes are refused with the cause.
- identity: the same inputs give the same keys on any machine; two definitions give two
  result keys and one incident key; a superseding result keeps its key with the next revision.
- units: every unit in the shipped packs resolves; incompatible conversions (bar + Cel, EUR +
  USD) are refused.
- hashes: adding an optional key to the language leaves every existing rule's def_hash
  unchanged (canonical form never writes defaults).
- context: every existing context destination (SQL, Kafka, MQTT) is unchanged and its tests pass.
Code rules (Rust guidelines audit): typed errors that keep their causes; `#[expect(..., reason)]`
instead of `allow`; Debug on public types; `# Errors` and `# Panics` docs; no blocking work on
async workers; one injected clock; no glob or foreign re-exports, one public path per item;
every limit named and explained. No kind, vendor or tag name in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage refuses);
the known-answer tests.

## Result
Commit: this commit on `main-work/rules-engine`; Review 1 fixes only, with current main (`e3d70e2`) merged in `92f7ca8`.
Review 1.1–3: integer fields refuse float text; explicit schema order at every level, sorted open names, canonical quantity numbers/UCUM, empty optional containers/defaults omitted, `min` refused; proven by `review_canonical_numbers_empty_defaults_and_property_order` and the independent canonical fixture.
Review 1.4: `pack_digest` hashes the four counted lists; records 27–30 reject changed payloads or stored hashes/digests; each definition known-answer test checks both mutations.
Review 1.5: all 13 record vectors use distinct same-typed fields; Python hashlib independently generates result/incident/action/lineage vectors; `independently_derived_identity_vectors` passes and `tools/rules-kat.py --rust` regenerates identical formatted checks/fixtures.
Review 1.6: lone `when[].hysteresis` has its schema shape and returns matchable `NotInThisVersion`, proven by `every_reserved_shape_validates_but_is_unavailable` without `every`.
Review 1.7: `python tools/rules-rollback.py <older-binary>` now reuses the real-WAL test to read the sealed raw record before/after site.toml and verify raw beside actual logs 5/6. Running with the pre-change binary refused UnsafeStorage on overlay; laptop must run it, no config-only success claim.
Review 1.8: undeclared packages cannot open either rules or definitions logs; `undeclared_package_never_opens_or_receives_rules_evidence` passes.
Review 1.9–10: library YAML events distinguish unquoted `*`/`!=`/apostrophes from anchors/tags; document/core/pack refusals are typed, Site holds SiteId and folder errors name the path; `yaml_events_distinguish_plain_expression_text_from_graph_features`, hostile-input and site tests pass.
Review 1.11: all five named formatting sites corrected; `cargo fmt --all -- --check` and touched-crate clippy (core, rules-lang, sink-process, wal, bin; `--all-targets -- -D warnings`) pass on pinned Rust 1.99.1.
Focused tests: 247 core tests pass; final language tests pass 13/13 both normally and with `--features canonical-order-test` (serde_json preserve_order), including large float/negative-zero canonical round trips.
Workspace: `cargo test --workspace --no-fail-fast`: 1,838 passed, 114 failed (111 explicit storage refusals plus the 3 documented wrappers), 37 existing ignores; final language edits additionally covered by both 13-test runs above.
Dependency scan: language-root cargo-deny passes advisories, bans, licenses and sources; CEL fallback remains accepted, no advisory exception added.
Load/security: existing bounded/repeated-admission, hostile/truncated-frame and capability suites pass; unknown empty keys cannot disappear into canonicalization, tampered definitions are refused, no runtime queue/clock/remote action path added.
Tutorial: nothing user-facing to try; contracts-only fixes. Storage refusals and the three mapping-review wrappers are named below for local/block-disk review; guard unchanged.

### Tests explicitly refused for UnsafeStorage

All 111 were explicitly refused in the Review 1 workspace run. These include errors
displaying the same cause as “unsupported WAL filesystem”, “not trusted with durability”
or “refusing to open WAL on untrusted storage”. The rules WAL test was also refused by
`python tools/rules-rollback.py <older-binary>`; run that command on local/block storage.

- `-p kyubi-bin --bin kyubi` — `inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`
- `-p kyubi-bin --bin kyubi` — `inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links`
- `-p kyubi-bin --bin kyubi` — `inspect::tests::corruption_is_reported_without_repair_or_byte_mutation`
- `-p kyubi-bin --bin kyubi` — `inspect::tests::generic_business_fields_and_two_source_fixture`
- `-p kyubi-bin --bin kyubi` — `inspect::tests::inspection_policy_controls_warm_business_index_pages`
- `-p kyubi-bin --bin kyubi` — `inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs`
- `-p kyubi-bin --bin kyubi` — `inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances`
- `-p kyubi-bin --bin kyubi` — `log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address`
- `-p kyubi-bin --bin kyubi` — `log_view::tests::live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail`
- `-p kyubi-bin --bin kyubi` — `log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words`
- `-p kyubi-bin --bin kyubi` — `log_view::tests::tag_gaps_since_and_json_pick_what_they_say`
- `-p kyubi-bin --bin kyubi` — `log_view::tests::verify_prints_records_segments_and_head_and_reports_damage`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal`
- `-p kyubi-bin --bin kyubi` — `mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export`
- `-p kyubi-bin --bin kyubi` — `mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed`
- `-p kyubi-bin --bin kyubi` — `operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap`
- `-p kyubi-bin --bin kyubi` — `operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements`
- `-p kyubi-bin --bin kyubi` — `operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable`
- `-p kyubi-bin --bin kyubi` — `operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements`
- `-p kyubi-bin --bin kyubi` — `operations::tests::unobserved_destination_position_is_not_zero_backlog`
- `-p kyubi-bin --bin kyubi` — `replica::tests::local_replica_import_refuses_and_alarms_a_fork`
- `-p kyubi-bin --bin kyubi` — `replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head`
- `-p kyubi-bin --bin kyubi` — `replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair`
- `-p kyubi-bin --bin kyubi` — `run::source_handover::replacing_one_worker_preserves_the_other_and_seals_its_entire_tail`
- `-p kyubi-bin --bin kyubi` — `run::tests::an_oversized_record_becomes_a_loss_gap_between_its_neighbours`
- `-p kyubi-bin --bin kyubi` — `run::tests::backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back`
- `-p kyubi-bin --bin kyubi` — `run_backfill::tests::a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict`
- `-p kyubi-bin --bin kyubi` — `run_backfill::tests::a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate`
- `-p kyubi-bin --bin kyubi` — `run_backfill::tests::an_outage_is_one_history_job_through_the_first_sealed_good_reading`
- `-p kyubi-bin --bin kyubi` — `run_backfill::tests::damaged_membership_scan_never_prunes_from_a_partial_answer`
- `-p kyubi-bin --bin kyubi` — `run_backfill::tests::endpoint_scope_excludes_old_disk_and_recent_dedupe_keys`
- `-p kyubi-bin --bin kyubi` — `run_backfill::tests::small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold`
- `-p kyubi-bin --bin kyubi` — `run_business::tests::business_receipt_waits_for_sync_and_retry_survives_reopen`
- `-p kyubi-bin --bin kyubi` — `run_business::tests::native_retained_delivery_uses_existing_writer_and_independent_wal_readback`
- `-p kyubi-bin --bin kyubi` — `run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit`
- `-p kyubi-bin --bin kyubi` — `run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::collection_revision_is_validated_without_mutating_active`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache`
- `-p kyubi-bin --bin kyubi` — `run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot`
- `-p kyubi-bin --bin kyubi` — `run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence`
- `-p kyubi-bin --bin kyubi` — `run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen`
- `-p kyubi-bin --bin kyubi` — `workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity`
- `-p kyubi-bin --bin kyubi` — `workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`
- `-p kyubi-bin --bin kyubi` — `workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision`
- `-p kyubi-bin --bin kyubi` — `workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection`
- `-p kyubi-bin --bin kyubi` — `workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options`
- `-p kyubi-bin --bin kyubi` — `workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config`
- `-p kyubi-bin --test adapter_packages` — `installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration`
- `-p kyubi-bin --test adapter_packages` — `installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime`
- `-p kyubi-bin --test command_audit` — `the_existing_cli_reads_and_verifies_the_separate_command_wal`
- `-p kyubi-bin --test context_schema` — `company_pack_and_no_pack_work_through_native_mapping_commands`
- `-p kyubi-bin --test parquet_export` — `exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file`
- `-p kyubi-bin --test workspace_cli` — `ingress_component_file_uses_shared_review_reopen_and_stale_protection`
- `-p kyubi-bin --test workspace_cli` — `inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal`
- `-p kyubi-command --test execution` — `in_flight_claim_survives_real_wal_restart_and_never_reexecutes`
- `-p kyubi-command --test execution` — `kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout`
- `-p kyubi-command --test execution` — `orphan_confirmation_remains_replayable_after_a_second_wal_restart`
- `-p kyubi-command --test execution` — `timed_release_survives_real_wal_restart_without_redispatch`
- `-p kyubi-config --test workspace_snapshot` — `captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer`
- `-p kyubi-config --test workspace_snapshot` — `injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused`
- `-p kyubi-config --test workspace_snapshot` — `relocated_reader_rejects_damaged_history_without_mutating_bytes`
- `-p kyubi-fins --test conformance` — `fins_package_passes_unchanged_shared_suite`
- `-p kyubi-gateway --bin kyubi-gateway` — `observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart`
- `-p kyubi-gateway --test business_evidence` — `damage_after_open_is_not_accepted_as_normal_source_evidence`
- `-p kyubi-gateway --test business_evidence` — `exact_durable_source_is_required_instead_of_a_caller_supplied_payload`
- `-p kyubi-gateway --test business_worker` — `supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen`
- `-p kyubi-gateway --test configuration_input` — `describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy`
- `-p kyubi-iec104 --test conformance` — `iec104_package_passes_unchanged_shared_suite`
- `-p kyubi-kafka --test conformance` — `installed_kafka_delivery_contract`
- `-p kyubi-mqtt --test context_goldens` — `old_sealed_records_reopen_from_a_real_disposable_wal`
- `-p kyubi-mqtt --test installed` — `installed_json_delivery_contract`
- `-p kyubi-mqtt --test installed` — `installed_sparkplug_delivery_contract`
- `-p kyubi-mqtt --test kokonoe_position` — `broker_down_never_blocks_or_slows_ingest`
- `-p kyubi-sink-process --test installed` — `unregistered_installed_package_delivery_contract`
- `-p kyubi-source-process --lib` — `outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery`
- `-p kyubi-source-process --test session` — `shared_qualification_requires_a_real_process_outage_and_sealed_recovery`
- `-p kyubi-wal --test rules_logs` — `rules_and_definitions_roundtrip_beside_unchanged_raw`
- `-p native-bacnet --test conformance` — `installed_shared_source_contract`
- `-p native-dnp3 --test conformance` — `installed_shared_source_contract`
- `-p native-http-in --test conformance` — `installed_shared_source_contract`
- `-p native-influxdb --test conformance` — `installed_sink_shared_contract`
- `-p native-melsec-mc --test conformance` — `installed_shared_source_contract`
- `-p native-mtconnect --test conformance` — `installed_shared_source_contract`
- `-p native-mysql --test conformance` — `data_profiles_contract`
- `-p native-mysql --test conformance` — `installed_sink_shared_contract`
- `-p native-postgres --test conformance` — `data_profiles_contract`
- `-p native-postgres --test conformance` — `installed_sink_shared_contract`
- `-p native-sqlserver --test conformance` — `installed_sink_shared_contract`
- `-p native-telegraf-in --test conformance` — `installed_shared_source_contract`
- `-p native-webhook --test conformance` — `installed_sink_shared_contract`
- `-p template-sink --test conformance` — `copied_sink_passes_unchanged_delivery_suite`
- `-p template-source --test conformance` — `copied_source_passes_unchanged_suite_and_refuses_incompatible_peer`
- `-p template-source --test conformance` — `kill_before_seal_and_restart_after_seal_never_skip_or_repeat`
- `-p template-source --test conformance` — `socket_loss_during_read_recovers_through_the_shared_source_contract`
- `-p template-source --test conformance` — `socket_loss_during_sealed_receipt_recovers_through_the_shared_source_contract`

### Mapping-review tests whose wrapper hides the storage cause

The verified path is `mapping_review` → `mapping_commit::commit` →
`mapping_history::append` → default `WalWriter::open`. Two tests retain the history-not-sealed
message; the UI integration test instead fails its expected “Stored 1” status assertion.
No implementation change masks or bypasses the refusal.

- `-p kyubi-bin --bin kyubi` — `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`
- `-p kyubi-bin --bin kyubi` — `mapping_review::tests::first_import_accepted_and_history_record_matches`
- `-p kyubi-bin --bin kyubi` — `mapping_review::tests::stale_base_refused_when_another_commit_lands`

## Review 1 (2026-11-17)

Good: all 13 records, codes, log kinds 5 and 6, every identity and domain tag, LogRef and
Position, the keys, the capability label, id rules, kyubi-core placement and the raw-log
guard match the page. The CEL fallback and MIT-0 are accepted. Fix these, then say how each
is proven:

Frozen bytes (spec 2.5 is now explicit, re-read it):
1. Numbers: `version: 4` and `version: 4.0` give two def_hash values (rule-v1.json:14-18,
   binding-v1.json:30, document.rs:147). Integer fields accept integer text only; numbers are
   written in one canonical form.
2. Key order: nested keys are sorted bytewise by serde_json's map, top level is not. Write
   every level in the JSON Schema's property order, explicitly; input order stays free. Add a
   test that fails if serde_json `preserve_order` is switched on.
3. Empty `actions: []` / `let: {}` are written; write them as absent. One duration spelling
   (refuse `min`).
4. RulesPackRevision digest: use the function now in 2.5; definition records (27 to 30) are
   refused on validate when their stored hash or digest does not match their bytes.

Tests:
5. Known answers: give every field a distinct value in tools/rules-kat.py (two hashes, two
   strings, two times never equal), so a swap of two same-typed fields fails. Produce the
   result, incident, action and lineage key vectors independently (Python hashlib over the
   same encoding), not copied from Rust output.
6. A `when[]` with only `hysteresis` must be refused "not in this version", not with a shape
   error; drop the `every` that hides it in contracts.rs:215.
7. rules-rollback.py must prove the older binary starts and reads its raw log, not only
   `settings show`.

Smaller:
8. A package without the capability must not open the definitions log either (sink-process
   lib.rs:360).
9. The YAML admission check refuses unquoted values with `*` or `!=`, and an apostrophe turns
   the anchor/tag check off for the rest of the file (document.rs:394-401): parse with the
   YAML library's events, not text matching.
10. Typed errors: refusals are strings (document.rs:44, wire.rs:9, pack Invalid); give each
    refusal a kind, with "not in this version" a variant callers can match. `site.rs:10`
    should hold a SiteId; `Error::Folders` names the path.
11. rustfmt: inspect.rs:586, log_view.rs:555, contracts.rs:28, rules_logs.rs:64,
    sink-process lib.rs:360-364 are not formatted. Run `cargo fmt --all -- --check` on the
    whole workspace before Result.
The text view placeholder and `ends_at: tick` accepted now are fine (1A2 and the page's
example). Keep the branch on the current origin/main.
