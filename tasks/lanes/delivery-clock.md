# Delivery contract on a test clock
Status: STUCK (owner 2026-11-20: "we are testing from yesterday night")

Branch: main-work/delivery-clock, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/delivery-clock.md on branch main-work/delivery-clock, then build it.`

## Why
The shared delivery contract (kit in crates/kyubi-sink-process/src/conformance.rs and
conformance-load.toml) runs in about 12 places: installed_sink_shared_contract and
data_profiles_contract in native-influxdb, native-mysql, native-postgres, native-sqlserver,
native-webhook; kyubi-kafka; installed_sparkplug_delivery_contract (MQTT); template-sink
copied_sink_passes_unchanged_delivery_suite; the unregistered, link, JSON and site-key delivery
contracts. Each copy took 17-20 minutes on the laptop on 2026-11-20 (logs: "has been running
for over 60 seconds", "finished in 1,100-1,220 s"), because outages, reconnect backoff and
timers are real waits. Most of every night run is these copies.

## Build
1. The kit takes a clock it is given (the same port the production code already uses for
   backoff and timers, kyubi_core::retry and the runtime's time source; add one only if none
   exists, in the place the design rules allow). Every outage, backoff and timeout in the
   contract runs on a test clock that is advanced, not waited.
2. Same cases, same checks, same counts; nothing dropped or weakened. Each case still proves
   its outcome from what the destination received, not from the clock.
3. One real-time run of the whole contract stays, in one place only, run by the nightly full
   run (not by the affected run).
4. Any test over 10 s in the affected run after this is listed in Result with its reason.

Not in this lane: kyubi-core (the core split runs at the same time and owns it). If a clock port
must be added in kyubi-core, stop and write it in Result instead.

## Load and security (rules 14)
The contract's load and outage cases keep their sizes; only waiting changes. A race that the
real clock hid must show on the test clock: run the contract 20 times in a row, all pass.

## Done when
Every copy of the contract runs in under 60 s on the laptop (paste the times), the real-time run
passes once, 20 runs in a row pass, and the affected run passes.

## Result

The delivery kit uses Tokio’s runtime clock for pacing, retry deadlines, injected latency and the supervisor’s monotonic clock. The fixture keeps real package I/O and durable bookmark writes. The nightly workflow runs one ignored real-time copy of the same suite. Case counts, backlog sizes and destination assertions are preserved. This change adds no user-facing operation or data path.

Rust 1.99.1 and the locked dependencies were installed under the writable workspace. Verification ran on Linux overlay storage. The log refused the first WAL open. Full contract durations, the laptop target of 60 seconds, load and outage outcomes, and a successful nightly run still need a supported disk.

### Affected proof

519 timed tests passed. Of 110 failures, 106 reported overlay refusal. The check compared the working tree with `origin/main`. The harness reported elapsed time per test.

```text
changed files: 9; touched crates: 2; affected: 20
== fmt: ok
== clippy: ok
== architecture: ok
error: 20 targets failed:
    `-p kyubi-base --lib`
    `-p kyubi-bin --test adapter_packages`
    `-p kyubi-bin --test command_audit`
    `-p kyubi-bin --test context_schema`
    `-p kyubi-bin --test parquet_export`
    `-p kyubi-bin --test workspace_cli`
    `-p kyubi-kafka --test conformance`
    `-p kyubi-mqtt --test context_goldens`
    `-p kyubi-mqtt --test installed`
    `-p kyubi-mqtt --test kokonoe_position`
    `-p kyubi-role-central --lib`
    `-p kyubi-role-screen --lib`
    `-p kyubi-sink-process --test installed`
    `-p native-influxdb --test conformance`
    `-p native-mysql --test conformance`
    `-p native-postgres --test conformance`
    `-p native-sqlserver --test conformance`
    `-p native-webhook --test conformance`
    `-p sealed-link --test link`
    `-p template-sink --test conformance`
== tests: FAILED
AFFECTED RUN FAILED: base origin/main, 20 crates, head c5cee7e2
```

### Contract timings

Elapsed seconds from the test harness include fixture setup and teardown. Each overlay entry ended at WAL creation. The SQL site-key test exercises the delivery path with its own database fixture.

| Package | Test | Seconds | Outcome |
| --- | --- | ---: | --- |
| kyubi-kafka | `installed_kafka_delivery_contract` | 15.154 | Overlay refusal |
| kyubi-mqtt | `installed_json_delivery_contract` | 19.695 | Overlay refusal |
| kyubi-mqtt | `installed_sparkplug_contracts_pass_with_templates_on` | 20.108 | Overlay refusal |
| kyubi-mqtt | `installed_sparkplug_delivery_contract` | 19.566 | Overlay refusal |
| kyubi-sink-process | `unregistered_installed_package_delivery_contract` | 0.049 | Overlay refusal |
| kyubi-sql-sink | `site_keys_load_replay_and_trigger_refusal_use_shared_delivery` | 31.861 | Passed |
| native-influxdb | `installed_sink_shared_contract` | 18.380 | Overlay refusal |
| native-mysql | `data_profiles_contract` | 17.895 | Overlay refusal |
| native-mysql | `installed_sink_shared_contract` | 17.562 | Overlay refusal |
| native-postgres | `data_profiles_contract` | 21.102 | Overlay refusal |
| native-postgres | `installed_sink_shared_contract` | 21.007 | Overlay refusal |
| native-sqlserver | `installed_sink_shared_contract` | 21.038 | Overlay refusal |
| native-webhook | `data_profiles_contract` | 0.003 | Passed with zero matching webhook profiles |
| native-webhook | `installed_sink_shared_contract` | 21.895 | Overlay refusal |
| sealed-link | `installed_link_passes_the_shared_destination_contract` | 20.600 | Overlay refusal |
| template-sink | `copied_sink_passes_unchanged_delivery_suite` | 7.374 | Overlay refusal |
| kyubi-sink-process | `real_time_delivery_contract` (separate nightly command) | 0.047 | Overlay refusal |

All 20 consecutive invocations of `unregistered_installed_package_delivery_contract` stopped at the same overlay refusal. Elapsed seconds in run order were 0.071, 0.047, 0.051, 0.045, 0.043, 0.047, 0.045, 0.054, 0.045, 0.048, 0.059, 0.060, 0.055, 0.046, 0.072, 0.061, 0.063, 0.062, 0.069, 0.047. Both focused clock regressions passed 20 consecutive invocations, covering overlapping waits, cancellation and a blocking bookmark save.

### Tests over 10 seconds

| Package | Test | Seconds | Work measured |
| --- | --- | ---: | --- |
| kyubi-kafka | `installed_kafka_delivery_contract` | 15.154 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| kyubi-mqtt | `both_faces_confirm_context_before_advancing_and_rebirth_never_regresses_it` | 11.891 | Exercises installed JSON and Sparkplug sessions, including retained publications and rebirth. |
| kyubi-mqtt | `a_month_of_running_keeps_what_is_remembered_per_topic_bounded` | 12.170 | Replays 30,000 readings across six restarts and queries the persisted evidence. |
| kyubi-mqtt | `context_honors_the_same_selection_and_clears_previous_retained_ownership` | 12.222 | Runs the context contract twice for each installed MQTT format to verify retained ownership. |
| kyubi-mqtt | `installed_json_delivery_contract` | 19.695 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| kyubi-mqtt | `installed_sparkplug_delivery_contract` | 19.566 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| kyubi-mqtt | `installed_sparkplug_contracts_pass_with_templates_on` | 20.108 | Re-executes the harness with the pinned template layout, installs its MQTT fixtures and reaches storage refusal. |
| kyubi-sql-sink | `site_keys_load_replay_and_trigger_refusal_use_shared_delivery` | 31.861 | Writes 10,000 rows through the SQL fixture, checks the temporal join and exercises trigger refusal. |
| native-influxdb | `installed_sink_shared_contract` | 18.380 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| native-mysql | `data_profiles_contract` | 17.895 | Installs and qualifies each matching data profile and starts its simulator before storage refusal. |
| native-mysql | `installed_sink_shared_contract` | 17.562 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| native-postgres | `data_profiles_contract` | 21.102 | Installs and qualifies each matching data profile and starts its simulator before storage refusal. |
| native-postgres | `installed_sink_shared_contract` | 21.007 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| native-sqlserver | `hostile_values_are_stored_exactly_or_refused_never_run` | 11.003 | Installs the SQL Server fixture and verifies hostile values against the remote rows and refusal evidence. |
| native-sqlserver | `installed_sink_shared_contract` | 21.038 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| native-webhook | `installed_sink_shared_contract` | 21.895 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |
| sealed-link | `installed_link_passes_the_shared_destination_contract` | 20.600 | Creates installed fixtures, opens the WAL and tears the fixtures down after storage refusal. |

### Overlay failures

The following affected tests reported overlay storage refusal directly or through a child process. The separate nightly test is listed in the timings above.

**kyubi-base** (`unittests src/lib.rs`)

```text
inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append
inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links
inspect::tests::corruption_is_reported_without_repair_or_byte_mutation
inspect::tests::generic_business_fields_and_two_source_fixture
inspect::tests::inspection_policy_controls_warm_business_index_pages
inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances
inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs
log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address
log_view::tests::live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail
log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words
log_view::tests::tag_gaps_since_and_json_pick_what_they_say
log_view::tests::verify_prints_records_segments_and_head_and_reports_damage
mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once
mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once
mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it
mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker
mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal
mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import
mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit
mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history
mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent
mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows
mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is
mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports
mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed
mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change
mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export
operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap
operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements
operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable
operations::tests::unobserved_destination_position_is_not_zero_backlog
operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements
run::source_handover::replacing_one_worker_preserves_the_other_and_seals_its_entire_tail
run::tests::an_oversized_record_becomes_a_loss_gap_between_its_neighbours
run::tests::backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back
run_backfill::tests::a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict
run_backfill::tests::a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate
run_backfill::tests::an_outage_is_one_history_job_through_the_first_sealed_good_reading
run_backfill::tests::damaged_membership_scan_never_prunes_from_a_partial_answer
run_backfill::tests::endpoint_scope_excludes_old_disk_and_recent_dedupe_keys
run_backfill::tests::small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold
run_business::tests::business_receipt_waits_for_sync_and_retry_survives_reopen
run_business::tests::native_retained_delivery_uses_existing_writer_and_independent_wal_readback
run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit
run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix
run_reload::tests::a_start_without_a_context_reads_none_of_the_log_for_an_earlier_one
run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary
run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval
run_reload::tests::collection_revision_is_validated_without_mutating_active
run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition
run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle
run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache
run_reload::tests::the_context_hint_is_trusted_only_for_a_context_record_of_this_log
run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence
run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen
run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot
workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction
workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options
workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity
workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision
workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection
workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config
```

**kyubi-bin** (`tests/adapter_packages.rs`)

```text
installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime
installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration
```

**kyubi-bin** (`tests/command_audit.rs`)

```text
the_existing_cli_reads_and_verifies_the_separate_command_wal
```

**kyubi-bin** (`tests/context_schema.rs`)

```text
company_pack_and_no_pack_work_through_native_mapping_commands
```

**kyubi-bin** (`tests/parquet_export.rs`)

```text
exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file
```

**kyubi-bin** (`tests/workspace_cli.rs`)

```text
inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal
site_changes_through_review_and_apply_without_editing_the_applied_file
ingress_component_file_uses_shared_review_reopen_and_stale_protection
```

**kyubi-kafka** (`tests/conformance.rs`)

```text
installed_kafka_delivery_contract
```

**kyubi-mqtt** (`tests/context_goldens.rs`)

```text
old_sealed_records_reopen_from_a_real_disposable_wal
```

**kyubi-mqtt** (`tests/installed.rs`)

```text
installed_json_delivery_contract
installed_sparkplug_delivery_contract
installed_sparkplug_contracts_pass_with_templates_on
```

**kyubi-mqtt** (`tests/kokonoe_position.rs`)

```text
broker_down_never_blocks_or_slows_ingest
```

**kyubi-role-central** (`unittests src/lib.rs`)

```text
replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head
replica::tests::local_replica_import_refuses_and_alarms_a_fork
replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair
```

**kyubi-role-screen** (`unittests src/lib.rs`)

```text
front_door::tests::a_confirm_from_the_page_seals_the_same_bytes_as_the_same_confirm_from_the_workbook
front_door::tests::a_change_on_a_stale_view_is_refused_with_its_reason_and_nothing_changes
front_door::tests::a_confirmed_measure_is_joined_by_tag_with_its_parent_unit_and_latest_value
front_door::tests::a_name_sent_back_for_a_new_look_keeps_sealing_its_readings_flagged_and_none_is_dropped
front_door::tests::a_taken_port_stops_only_the_door_says_why_once_and_status_shows_it
front_door::tests::a_stopped_source_shows_with_its_cause_and_an_old_sample_is_never_shown_as_live
front_door::tests::behaviour_names_tags_on_the_page_and_a_confirmation_carries_its_evidence
front_door::tests::hostile_calls_through_the_real_door_are_refused_audited_and_change_nothing
front_door::tests::latest_readings_show_value_quality_gap_and_the_meaning_once_mapped
front_door::tests::hostile_changes_are_refused_and_audited_and_nothing_changes
front_door::tests::reviewed_profiles_expose_declared_addresses_and_versions_but_no_settings_or_credentials
front_door::tests::site_assignment_is_explicit_and_storage_keeps_its_own_capacity_and_observation_time
front_door::tests::source_pages_filter_by_identity_before_applying_the_cursor
front_door::tests::the_shared_contract_suite_runs_unchanged_against_the_real_engine
front_door::tests::twenty_thousand_points_and_two_thousand_unsure_tags_stay_bounded_and_fast
front_door::tests::unsure_cohorts_name_exactly_the_existing_review_group
front_door::tests::with_no_pack_behaviour_says_nothing_and_everything_else_works_as_before
```

**kyubi-sink-process** (`tests/installed.rs`)

```text
unregistered_installed_package_delivery_contract
```

**native-influxdb** (`tests/conformance.rs`)

```text
installed_sink_shared_contract
```

**native-mysql** (`tests/conformance.rs`)

```text
data_profiles_contract
installed_sink_shared_contract
```

**native-postgres** (`tests/conformance.rs`)

```text
data_profiles_contract
installed_sink_shared_contract
```

**native-sqlserver** (`tests/conformance.rs`)

```text
installed_sink_shared_contract
```

**native-webhook** (`tests/conformance.rs`)

```text
installed_sink_shared_contract
```

**sealed-link** (`tests/link.rs`)

```text
installed_link_passes_the_shared_destination_contract
```

**template-sink** (`tests/conformance.rs`)

```text
copied_sink_passes_unchanged_delivery_suite
```

### Other failures

These diagnostics surfaced without an explicit overlay refusal.

| Package | Test | Diagnostic |
| --- | --- | --- |
| kyubi-base | `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree` | Expected the status message to contain “Stored 1”. |
| kyubi-base | `mapping_review::tests::first_import_accepted_and_history_record_matches` | Mapping history could not be sealed. |
| kyubi-base | `mapping_review::tests::stale_base_refused_when_another_commit_lands` | Mapping history could not be sealed. |
| kyubi-base | `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` | WAL refused the filesystem reported as NTFS. |
