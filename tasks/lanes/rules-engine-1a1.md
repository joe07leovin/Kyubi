# Rules engine, piece 1A1: the evaluator
Status: BUILT

Branch: main-work/rules-engine-1a1, from main-work/rules-engine (piece 1A0, under review).
Merge main-work/rules-engine into this branch whenever it moves (the 1A0 review may still
change bytes there); merge origin/main too. One commit per part. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-engine-1a1.md on branch main-work/rules-engine-1a1, then build piece 1A1.`

## Brief
Goal: WANT 2b. Build piece 1A1 of docs/designs/rules-engine.md (section 16, row 1A1): the
evaluator, in the new crate kyubi-rules-engine, on the contracts 1A0 froze. The page is the
design; where this brief and the page differ, the page wins; say so in Result.
Covers: three-valued logic (4.4); sample-and-hold with quality, hold_up_to and gaps (4.3);
event time incl. backfill (4.1); ticks sealed by the engine in the rules log and merged by
position (4.2); windows, closing, provisional and final, sealing only on change (4.5, 4.6);
late data and RuleSkip; as of event time (4.7: settings, rules pack, context snapshot); units
and conversion (4.12); counters (4.10, with the reserved `counter` key accepted now);
held(); triggers on_change (with deadband), on_rise, on_fall, every, hysteresis; for_each
and across (3); chained inputs `of: { result, instance }`; the core functions of section 5
rows Value, Window, Time-weighted, States, Counters, Change; result, incident and action keys
exactly as 4.8; incidents per the section 6 table for `flag` and `event`; ActionRequest sealed
as an intent, never sent; RuleHealth; checkpoints and the one restart rule (4.9); replay that
never writes the rules log; the expression evaluator for the bounded expressions 1A0 froze;
every 1A1 item in section 18.
Does not cover: delivery of the rules log to destinations, example A end to end, OEE, the
text view, the 20,000 x 1,000 load test, the tutorial (all 1A2); alarms, calendars, batches,
sequences, statistics (1B); lookups (1C); sending actions (2); signing and Git (3); Nexo (4).
Build on: kyubi-core rules records and keys (1A0), kyubi-rules-lang (schemas, canonical form,
checker, rules pack), the raw log reader and bookmark (as a destination reads), ContextSnapshot
records, the injected clock, tools/stress.
What breaks (each needs a test; a scenario test drives sealed records through the engine and
compares the rules log with an expected file):
- logic: every truth table of and/or/not/xor/at least N over true/false/unknown; complete vs
  incomplete; nothing fires on unknown.
- time: a reading late inside and outside late_up_to; a backfill filling a gap; source time
  missing or skewed; an input stale past hold_up_to; held() across a gap stays unknown, never
  resets; empty windows; settings changed mid-window and sealed "effective yesterday".
- identity: same inputs give the same keys on two machines; an edit gives new result keys and
  keeps the open incident and its key; a draft in replay shares nothing with live.
- crash: kill the engine at random points 100 times (between result and incident, between
  incident and action, mid-checkpoint): every record exactly once; restart within the target
  of 4.9 at 20,000 points.
- determinism: live, replay and restart produce byte-identical rules logs.
- state: a month of 1 s ticks for 1,000 instances stays inside the state budget; a rule over
  budget is refused at check.
- hostile: deep or huge expressions, division by zero, NaN, unit mismatch, a cycle through
  chained rules: refused at check or sealed as unknown, never a panic.
- load: report lag p99 at 2,000 points x 100 rules on the laptop-sized run (the full 20,000 x
  1,000 is 1A2).
Code rules: typed errors that keep their causes; `#[expect(..., reason)]` not `allow`; Debug
on public types; `# Errors` and `# Panics` docs; no blocking work on async workers; one
injected clock (rules never read the wall clock); no glob or foreign re-exports; every limit
named and explained; no kind, vendor or tag names in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage
refuses); the scenario tests; the crash test.

## Result

BUILT. Review 1 is fixed in twelve implementation commits, ab80718 through e89e1ee. Main 2c8e35f was merged first (f65211a); the latest 1A0 contract commit 2868d526 is already included.

1–2: refused edits seal Refused health and consume their definition position while independent rules continue; the complete graph orders downstream-first definitions, waits for missing inputs and refuses actual cycle members. Tests: edit_keeps_open_incident_and_refuses_action_rename, sealed_dependency_graph_orders_downstream_first_and_isolates_cycles, initial_cycles_do_not_prevent_independent_rules_from_starting.

3: backfill origins clamp to their gap bounds; sample/checkpoint overruns seal unknown plus health for affected rules and keep ticking. Tests: gap_uses_log_neighbors_and_backfill_origin_is_bounded, resource_overruns_degrade_rules_without_stopping_ticks. A degraded rule cannot authorize actions.

4: action timing is individual: final-only actions wait for confirmation, early actions retract on reversal, and a sibling's early cooldown does not suppress its final confirmation. mixed_actions_respect_individual_finality_in_both_orders covers both action orders and both final outcomes.

5–6: derived replay merges source heads by event time, preserving each log's order; append retry checks the actual durable head and appends only the missing suffix. Tests: derived_replay_merges_source_heads_in_event_time_order, advance_retry_uses_the_durable_prefix_head (a store fails after each durable prefix).

7: the crash child runs the real evaluator through host::advance, not precomputed records; the fixture asserts incidents/actions and guarantees a cut between them. hundred_process_kills_deduplicate_all_rules_records is correctly refused by UnsafeStorage on overlay; the laptop must run it. The 100 deterministic partial-seal cuts pass.

8: recovery reads bounded pages from the latest complete checkpoint and streams later tick transactions; it no longer accepts a whole-log slice. recovery_streams_from_latest_checkpoint_with_a_small_transaction_budget forbids obsolete reads after 1,000 ticks with a 32-record transaction budget. Unreadable latch/held/cooldown/incident history stays unknown with health; each affected hysteresis instance seals `state rebuilt: hysteresis latch unknown after an unreadable checkpoint format` and remains unknown until a threshold proves its state; the existing unreadable-format/second-restart/every-rebuild-cut tests pass.

9: removed the host's second transaction clone; unchanged metadata/indexes and retained envelopes share storage, retained byte lengths are accounted once, and action expiry uses indexed evidence ranges. unchanged_indexes_are_shared_until_metadata_changes proves copy-on-write isolation. Load: 100 batches / 20,000,000 exact final results, p99 13.614592630 s, sampled RSS peak 3,867,148,288 bytes / 6 GiB. The 250 ms target is missed; bounded batches backpressure the source without loss. Release measurements use in-memory sealed evidence on Linux with a four-core quota; WAL I/O requires supported storage.

10: sealed, effective-dated `tick_interval`, `checkpoint_interval`, `checkpoint_bytes`, `rule_state_budget` and `max_source_skew` control runtime policy; per-input rates use `input_rate.<rule-id>.<input-name>`. Durations use the injected pack (or integer milliseconds), sizes/rates are integer counts. `sealed_runtime_settings_activate_at_their_effective_tick_and_survive_restore` proves activation, admission and byte-identical continuation.

11–12: rise/fall retain the last known truth through unknown readings; cooldown, budget and expired-action outcomes use distinct additive health states 5–7, never Ok. Tests: edges_compare_with_last_known_value_across_unknown, action_suppression_never_claims_healthy_recovery (including codec roundtrip).

Checks: fmt PASS; all-target clippy on engine/lang/core with -D warnings PASS; evaluator non-storage suite PASS. Workspace coverage: 1,904 passed, 122 UnsafeStorage refusals, 3 mapping-history wrappers, 41 ignored; no other failures. Two cargo test --workspace --no-fail-fast attempts were interrupted by environment reconnects; completed targets were retained and the remaining built test binaries resumed individually, covering all 244 workspace test binaries. Workspace doctests also completed. Counts exclude repeated runs and nested child summaries. All three ignored resource measurements were run explicitly and passed.

Resource measurements: 20,000-point restart 1.030303099 s / 60 s, byte-identical continuation, peak RSS 800,759,808 bytes. Month: 2,592,000 one-second ticks / 1,000 instances with hourly readings and hourly five-second window endpoints, 30 checkpoints, maximum payload 2,064,316 bytes / 15,000,000; RSS 65,273,856 bytes; 62.832803897 s elapsed. Reproduce with tools/stress/rules.py and the release bounds executable; workloads/budgets remain tests/fixtures/bounds.json.

Time/identity: sealed expected files cover closing, lateness and held/gap/backfill/quality/skew/staleness; scenario tests cover historical settings/context/pack revisions and lineage, empty windows, trigger/event transitions, early confirmation/retraction, shared window keys and finality through chains, unknown across members, compatible carry-over, and edits preserving incident identity. Draft identities are `(rehearsal ID, frozen key)`. Downtime invents no ticks; the next observed tick advances cadence once, while unticked replay is explicitly derived-time and refuses time-only triggers.

Failure/hostile: `failed_output_and_missing_source_keep_bookmarks_for_retry` leaves state/bookmarks unchanged on read or seal failure; `unavailable_input_reports_health_even_when_no_trigger_fires` emits one unavailable/recovered transition and keeps the incident. Deep/huge/expanded expressions, zero division, NaN, incompatible units and chained cycles are refused or unknown, never executed externally; `expanded_let_chain_cannot_bypass_the_expression_depth_limit`, the function table and chained scenario prove these cases. Admission charges both retained samples and per-instance state; over-budget admission is refused.

Compatibility: original identity functions and existing record encodings remain unchanged; new health enum values are additive. Review 1's explicit mixed-action request supersedes the all-actions-same-act restriction in design section 2.1. No new third-party package was introduced; the fault wrapper reuses existing stores and WAL injection.

Tutorial/scope: nothing new to try through a user command; CLI, delivery, the tutorial, full plant-scale load and sending actions remain later pieces. All storage refusals are listed below for the laptop reviewer; no storage guard was bypassed.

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
- `-p kyubi-rules-engine --test crash`: `hundred_process_kills_deduplicate_all_rules_records`.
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

These mapping-history wrappers hide the same unsupported-storage refusal behind an outer assertion/error; rerun them on supported storage too:

- `-p kyubi-bin --bin kyubi`: `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`.
- `-p kyubi-bin --bin kyubi`: `mapping_review::tests::first_import_accepted_and_history_record_matches`.
- `-p kyubi-bin --bin kyubi`: `mapping_review::tests::stale_base_refused_when_another_commit_lands`.

## Review 1 (laptop, 2026-11-17, desk read; build checks wait for these fixes)
REDO. Fix all, one commit each, then mark BUILT again. Each fix needs a test that fails today.
1. One refused definition halts every rule for good (runtime.rs:1099-1151, every tick merges past
   it). Refuse that rule only: seal RuleHealth "refused" (spec state 4) and keep the rest running.
   Test: rename an action with an incident open, then prove other rules still tick.
2. plan::order (plan.rs:638-655) calls "downstream sealed before upstream" a cycle. Order by the
   whole graph; only a real cycle is refused, and per finding 1 only those rules.
3. One source halts the site: Backfill outside the gap bounds (history.rs:102) clamps to the
   bounds; a burst past samples_per_rule (history.rs:84) or a checkpoint over checkpoint_bytes
   (checkpoint.rs:273) degrades that rule (unknown + health), never an engine error.
   tests/history.rs:160 must assert carry-on, not is_err.
4. `act: early` read from the first action only (runtime.rs:1267). Decide per action: a final-only
   action never fires on a provisional result. Test [early notify, final ticket] both orders.
5. Derived-time replay with two raw logs (host.rs:569): merge logs in time order, not log by log.
6. advance retry (host.rs:144-153) re-appends without reading the writer head: after a partial
   durable append, retry from the real head. Test with a store that fails after N records.
7. The crash test kills a writer of precomputed records, not the engine. Kill the real engine
   process at each cut point, and use a fixture that does produce IncidentEvent and ActionRequest
   (assert it does), incl. a cut between them.
8. Recovery takes the whole rules log (recover(&[Envelope]), host.rs:314). Recover from the last
   checkpoint forward, streaming; memory bounded by settings, proved by a test.
9. Lag p99 15.8 s vs 250 ms: two whole-Engine clones per tick (host.rs:145, runtime.rs:191),
   re-encoding all retained envelopes (runtime.rs:551), a scan of every reading per action
   (runtime.rs:1407). Work per tick must scale with what changed. Meet 250 ms or show the number.
10. tick_interval, checkpoint_interval, checkpoint_bytes, rule_state_budget, max_source_skew sit
    in a fixed Policy (plan.rs:17). Read them from sealed SettingsRevision, effective-dated;
    input_rate per input. Test a sealed change takes effect at its time.
11. Decision: rise/fall compare with the last known value, so false, unknown, true is a rise.
12. Cooldown, budget and "too old" are sealed as HealthState::Ok (runtime.rs:1390, 1428, 1448).
    Use their own states or skip records so health keeps its meaning.
