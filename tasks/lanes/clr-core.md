# CLR core: one model, many languages (shared by every adapter)
Status: DONE (merged 2026-11-19 after the laptop review: workspace and smoke)

Branch: main-work/clr-core, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/clr-core.md on branch main-work/clr-core, then build it.`

## Brief
Goal: the shared layer every adapter plugs into, so an adapter only supplies its wire
languages. Three layers, each a two-way translator into the one below:
1. wire language (a protocol dialect) <-> 2. value model (the sealed reading: channel, value,
time, quality, unit, source names; exists, unchanged) <-> 3. meaning (ontology via the
confirmed mapping; exists) <-> outward dialects (a company UNS, a site's own tables).
Exists and is reused, not rewritten: the reading record and sealed log, the confirmed mapping
with history, the context schema and company packs, writing into a site's own tables
(kyubi-sink-process context_publication), the MQTT output layout (kyubi-mqtt layout.rs) and
Sparkplug codec, the adapter starter kit (018).

Build:
1. Profile contract: one interface for a wire language: decode wire -> value-model records
   and encode value-model records -> wire, plus what it can do (read, write, both). Binary
   languages implement it in code (decoder modules); text and JSON languages are profile
   files run by one generic engine: topic or path pattern segments, payload paths for value,
   time, quality and unit, time format, quality table, value type rules. A profile file is
   data reviewed like a package file (digest), never code. Errors are typed; a bad profile is
   refused when loaded, never at message time.
2. Compiled translation tables: on any change to a profile, the mapping or a schema pack,
   build an immutable table per direction (ingress: wire key -> channel; egress: channel ->
   path, key, encoder), validate it (no duplicates, required slots filled or listed as gaps),
   seal its digest with the change, and swap it in atomically (one pointer swap; compilation
   stays off the message path). Per message: one lookup plus decode or encode; nothing
   reads the ontology at message time. The last sealed TranslationTableRevision before
   a reading names its table digest.
   Each swap seals digest, what changed, author and time; readings stay unchanged.
   The ordered append boundary finishes old-table readings before sealing the revision,
   then admits new-table readings; compilation runs concurrently. An unknown wire key on
   ingress is sealed under its raw address as not mapped yet and counted; never dropped
   or held waiting for mapping.
3. Schema-pack runtime for a company UNS: per ontology kind and measure, a path template from
   the thing's place (enterprise, site, area, line, thing, measure) and name/key spellings;
   outward (publish at the company's path) and inward (map an existing UNS path back to kind
   and measure). Whatever the pack demands that the model cannot fill is a listed gap, never
   guessed. Settings and templates are data; no names of kinds, sites or vendors in code.
4. Shared proof kit in the starter kit, which every adapter's tests call in one line: round
   trip per profile (wire -> model -> wire byte-equal where the language is lossless, stated
   per language where not); translation cost per message measured and reported beside the
   adapter's top rate (fails only if translation is the slowest step, measured, never against
   a fixed number); swap under load (change the mapping while values flow at the adapter's
   measured rate: nothing lost, doubled or reordered, each record resolves to its table digest by log order);
   hostile profile and pack (malformed, huge, conflicting) refused at load.
5. Prove it is generic with two reference profiles in two unlike families and no adapter
   change: a JSON-over-HTTP shape (native-http-in) and a CSV column layout, each a profile
   file. The MQTT languages and the Sparkplug decoder come in the next lane on top of this.
Owner exception: add the sealed TranslationTableRevision record; existing encodings stay unchanged.
Don't: change the reading record or existing record/envelope encodings; copy mapping or
schema logic into an adapter; add per-vendor code; hard-code limits (settings).
What breaks (tests): every item above; a profile change mid-run; two profiles claiming one
wire key; a pack whose path template collides; 20,000 channels compiled and swapped with the
compile time and memory reported.
Check: fmt; clippy -D warnings; the affected crates' tests; `cargo test --workspace` (name
refused tests); a short design note in docs/designs/ (one page, the three layers and the
compile-and-swap) and the tutorial step that adds a new JSON shape with only a file.

## Result

BUILT. Added the shared profile/compiled-table/runtime/proof layer and the owner-approved TranslationTableRevision (record code 65: digest, change, author, time); existing reading/envelope encodings stay unchanged.

- Provenance: the last preceding revision in the raw log applies to each reading. The ordered append gate finishes old work before the revision and new work after it; old outward snapshots remain valid. in_flight_old_reading_finishes_before_revision_and_new_reading and swap_under_load_preserves_order_and_last_revision_provenance prove the boundary.
- Profiles: one Language port for binary code and one bounded JSON/CSV interpreter, exact numeric digits, explicit read/write/both and fidelity, integer millisecond/second time, reversible quality tables, units, object-member JSON selectors and CSV columns; reviewed files reuse PinnedText. two_families_roundtrip_and_exact_numeric_digits and binary_codecs_use_the_same_lossless_port_and_direction_is_explicit pass. JSON/CSV encoding normalizes whitespace/quoting and emits declared fields; sealed translated readings retain exact wire_bytes too.
- Tables/meaning: canonical digest covers captured mapping/schema revision, profile digests, company pack, bounds, cells and resolved meanings. Existing ContextResolver and extracted schema_pack::render_template are reused; no ontology lookup per message. Duplicate claims/colliding paths refuse compilation; absent confirmed slots are listed gaps. Company inward/outward paths, empty packs and profile-only/pack-only changes are tested. Unknown addresses seal exact raw bytes and increment the unmapped count.
- Integration/scope: native-http-in prepares an optional pinned translation-profile.json once per connection and retains its existing listener/receipt lifecycle. Runtime is the shared host seam over LogStore; existing collectors are not automatically migrated to it. Site SQL mapping and MQTT/Sparkplug paths are reused unchanged; their language rollout is later. No new third-party dependency.
- Proof kit: adapters call proof::contract with their language, messages, two tables, hostile fixtures and real transport/storage step. It checks round trips (byte equality for declared lossless codecs), hostile admission, relative cost, swap ordering/counts and preceding revision digests. Starter-kit instructions are updated.
- Load: 2,000 readings under concurrent swap, none lost/doubled/reordered; 20,000 channels compile in 1.153570924 s and compile+swap in 1.221053481 s. Sampled process RSS peak 193,224,704 bytes at 0.5 s sampling, including fixture and both tables. Reproduce: python tools/build_setup.py -- python tools/stress/translation.py (debug build, Linux, four-core quota).
- Cost: shared JSON proof measured decode+encode 82.781 us versus synchronized file delivery 537.600 us/message; CSV 166.551 us versus 299.335 us/message. Translation was not the slowest measured step. These are reference-profile/file-delivery measurements, not a claim of native HTTP or plant WAL maximum throughput; the separate real HTTP handoff/crash probe passes.
- Failure/security: malformed/huge/deep/duplicate/conflicting profiles and packs refuse admission; malformed data returns typed errors, hostile strings remain data, no code runs. Bad pinned bytes retain their I/O cause. Failed/uncertain append returns its cause and stops admission until streaming resume verifies the exact table digest; a hung old append cannot be overtaken by a revision. Native HTTP tests also prove auth refusal, bounded queues, partial refusal, outage once, crash retry and no early success.
- Checks: fmt PASS; affected all-target clippy -D warnings PASS, plus connector architecture-target clippy PASS; CLR contract 15 PASS; architecture 16 PASS. Workspace coverage: 1,884 passed, 121 UnsafeStorage refusals, 3 wrapped mapping-history refusals, 37 ignored; no other final failures. A reconnect interrupted cargo test --workspace --no-fail-fast; all 238 built test binaries and workspace doctests completed by resumable execution. Initial architecture failures were fixed by registering the new shared crate and adding its dependency-boundary check; that complete target was rerun.
- Tutorial: docs/tutorials/027-file-defined-language.md followed successfully against the real loopback listener/simulated host, both the reference shape and the file-only replacement without a rebuild. Design: docs/designs/clr-core.md. Default adapter behavior stays covered by the existing suites.
- Storage: no UnsafeStorage guard was bypassed. The laptop reviewer must run every refused test listed below; cloud results do not prove plant-disk durability.

### Storage-refused tests (laptop reviewer)

- `-p kyubi-bin --bin kyubi`: `front_door::tests::a_change_on_a_stale_view_is_refused_with_its_reason_and_nothing_changes`, `front_door::tests::a_confirm_from_the_page_seals_the_same_bytes_as_the_same_confirm_from_the_workbook`, `front_door::tests::a_stopped_source_shows_with_its_cause_and_an_old_sample_is_never_shown_as_live`, `front_door::tests::hostile_calls_through_the_real_door_are_refused_audited_and_change_nothing`, `front_door::tests::hostile_changes_are_refused_and_audited_and_nothing_changes`, `front_door::tests::latest_readings_show_value_quality_gap_and_the_meaning_once_mapped`, `front_door::tests::the_shared_contract_suite_runs_unchanged_against_the_real_engine`, `front_door::tests::twenty_thousand_points_and_two_thousand_unsure_tags_stay_bounded_and_fast`, `inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`, `inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links`, `inspect::tests::corruption_is_reported_without_repair_or_byte_mutation`, `inspect::tests::generic_business_fields_and_two_source_fixture`, `inspect::tests::inspection_policy_controls_warm_business_index_pages`, `inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs`, `inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances`, `log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address`, `log_view::tests::live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail`, `log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words`, `log_view::tests::tag_gaps_since_and_json_pick_what_they_say`, `log_view::tests::verify_prints_records_segments_and_head_and_reports_damage`, `mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker`, `mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once`, `mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once`, `mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it`, `mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history`, `mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import`, `mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal`, `mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit`, `mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent`, `mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows`, `mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports`, `mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is`, `mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change`, `mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export`, `mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed`, `operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap`, `operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements`, `operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable`, `operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements`, `operations::tests::unobserved_destination_position_is_not_zero_backlog`, `replica::tests::local_replica_import_refuses_and_alarms_a_fork`, `replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head`, `replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair`, `run::source_handover::replacing_one_worker_preserves_the_other_and_seals_its_entire_tail`, `run::tests::an_oversized_record_becomes_a_loss_gap_between_its_neighbours`, `run::tests::backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back`, `run_backfill::tests::a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict`, `run_backfill::tests::a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate`, `run_backfill::tests::an_outage_is_one_history_job_through_the_first_sealed_good_reading`, `run_backfill::tests::damaged_membership_scan_never_prunes_from_a_partial_answer`, `run_backfill::tests::endpoint_scope_excludes_old_disk_and_recent_dedupe_keys`, `run_backfill::tests::small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold`, `run_business::tests::business_receipt_waits_for_sync_and_retry_survives_reopen`, `run_business::tests::native_retained_delivery_uses_existing_writer_and_independent_wal_readback`, `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`, `run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit`, `run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix`, `run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval`, `run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary`, `run_reload::tests::collection_revision_is_validated_without_mutating_active`, `run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition`, `run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle`, `run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache`, `run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot`, `run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence`, `run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen`, `workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity`, `workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`, `workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision`, `workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection`, `workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options`, `workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config`.
- `-p kyubi-bin --test adapter_packages`: `installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration`, `installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime`.
- `-p kyubi-bin --test command_audit`: `the_existing_cli_reads_and_verifies_the_separate_command_wal`.
- `-p kyubi-bin --test context_schema`: `company_pack_and_no_pack_work_through_native_mapping_commands`.
- `-p kyubi-bin --test parquet_export`: `exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file`.
- `-p kyubi-bin --test workspace_cli`: `ingress_component_file_uses_shared_review_reopen_and_stale_protection`, `inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal`.
- `-p kyubi-command --test execution`: `in_flight_claim_survives_real_wal_restart_and_never_reexecutes`, `kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout`, `orphan_confirmation_remains_replayable_after_a_second_wal_restart`, `timed_release_survives_real_wal_restart_without_redispatch`.
- `-p kyubi-config --test workspace_snapshot`: `captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer`, `injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused`, `relocated_reader_rejects_damaged_history_without_mutating_bytes`.
- `-p kyubi-fins --test conformance`: `fins_package_passes_unchanged_shared_suite`.
- `-p kyubi-gateway --bin kyubi-gateway`: `observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart`.
- `-p kyubi-gateway --test business_evidence`: `damage_after_open_is_not_accepted_as_normal_source_evidence`, `exact_durable_source_is_required_instead_of_a_caller_supplied_payload`.
- `-p kyubi-gateway --test business_worker`: `supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen`.
- `-p kyubi-gateway --test configuration_input`: `describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy`.
- `-p kyubi-iec104 --test conformance`: `iec104_package_passes_unchanged_shared_suite`.
- `-p kyubi-kafka --test conformance`: `installed_kafka_delivery_contract`.
- `-p kyubi-mqtt --test context_goldens`: `old_sealed_records_reopen_from_a_real_disposable_wal`.
- `-p kyubi-mqtt --test installed`: `installed_json_delivery_contract`, `installed_sparkplug_contracts_pass_with_templates_on`, `installed_sparkplug_delivery_contract`.
- `-p kyubi-mqtt --test kokonoe_position`: `broker_down_never_blocks_or_slows_ingest`.
- `-p kyubi-sink-process --test installed`: `unregistered_installed_package_delivery_contract`.
- `-p kyubi-source-process --lib`: `outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery`.
- `-p kyubi-source-process --test session`: `shared_qualification_requires_a_real_process_outage_and_sealed_recovery`.
- `-p kyubi-wal --test rules_logs`: `rules_and_definitions_roundtrip_beside_unchanged_raw`.
- `-p native-bacnet --test conformance`: `installed_shared_source_contract`.
- `-p native-dnp3 --test conformance`: `installed_shared_source_contract`.
- `-p native-http-in --test conformance`: `installed_shared_source_contract`.
- `-p native-influxdb --test conformance`: `installed_sink_shared_contract`.
- `-p native-melsec-mc --test conformance`: `installed_shared_source_contract`.
- `-p native-mtconnect --test conformance`: `installed_shared_source_contract`.
- `-p native-mysql --test conformance`: `data_profiles_contract`, `installed_sink_shared_contract`.
- `-p native-postgres --test conformance`: `data_profiles_contract`, `installed_sink_shared_contract`.
- `-p native-sqlserver --test conformance`: `installed_sink_shared_contract`.
- `-p native-telegraf-in --test conformance`: `installed_shared_source_contract`.
- `-p native-webhook --test conformance`: `installed_sink_shared_contract`.
- `-p template-sink --test conformance`: `copied_sink_passes_unchanged_delivery_suite`.
- `-p template-source --test conformance`: `copied_source_passes_unchanged_suite_and_refuses_incompatible_peer`, `kill_before_seal_and_restart_after_seal_never_skip_or_repeat`, `socket_loss_during_read_recovers_through_the_shared_source_contract`, `socket_loss_during_sealed_receipt_recovers_through_the_shared_source_contract`.

These mapping-history wrappers fail after the same unsupported-storage refusal:

- `-p kyubi-bin --bin kyubi`: `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`.
- `-p kyubi-bin --bin kyubi`: `mapping_review::tests::first_import_accepted_and_history_record_matches`.
- `-p kyubi-bin --bin kyubi`: `mapping_review::tests::stale_base_refused_when_another_commit_lands`.
