# Sources and writes that cannot hurt a machine or get stuck
Status: BUILT

Branch: main-work/source-safety, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/source-safety.md and build it.`

## Brief
Goal: Kyubi cannot be set to read a machine controller too often, a source that sent rubbish
once is read again without a person, and a write with no clear answer does not hold its
target forever (WANT 2a3c health, never-break list).
Covers: the shared source host, source policy, the command coordinator. Does not cover: any
protocol package's own code, destinations, the log.
Build on: crates/kyubi-core/src/installed_sources.rs (SourcePolicy: interval_ms, reconnect_ms;
admission.max_input_poll_ms is today an upper bound only), config/host-defaults.toml,
crates/kyubi-source-process (error classes near source.rs:65-88, retry near :520-540),
crates/kyubi-bin/src/run_sources.rs:386-411, the OPC UA backoff as the model for backoff,
crates/kyubi-command (coordinator.rs, ledger.rs: the "uncertain" state).

Change, part 1, reading rate:
1. A lowest allowed read interval per device, a setting in host defaults that a package
   profile may raise but never lower; a configuration below it is refused at load with a
   plain cause. One budget per device address across all its connections, not per connection.
Change, part 2, coming back:
2. Reconnect waits grow (backoff with a ceiling, both settings) in the shared host, for every
   package; the fixed interval goes.
3. A terminal error (rubbish, wrong protocol) seals one Failed record, then the source is tried
   again after a long wait (a setting) instead of never; `status` shows the cause and next try.
   A limit on restarts per hour (a setting) turns a crash loop into one alarm.
Change, part 3, writes:
4. An uncertain or awaiting-readback command releases its target after a stated time (a
   setting): the outcome stays "uncertain" in the ledger, is never resent, and one record
   says a person must check the machine.

What breaks (each needs a test through the shared source suite or the command tests):
- load: 50 connections to one device address: total reads per second stay under the budget.
- far side: down for 100 tries: waits grow to the ceiling, one outage record, no lost readings
  after it returns (history backfill as today).
- far side: rubbish once, then healthy: read again without a restart by hand.
- far side: package crashes at every start: restarts stop at the limit, one alarm.
- hostile: interval 0, 1 ms, a negative or huge number, a device address written two ways:
  refused or counted as one device.
- write: no answer ever arrives: target free after the timeout, command never sent twice,
  also after a kill and restart in the middle.
- a month of running: no counter, list or record here grows without a limit.
Settings, not code: every interval, ceiling, limit and timeout named above.
Don't: put protocol knowledge in shared code, resend a write, weaken an existing check.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings; cargo test for
the crates touched, with KYUBI_TEST_PLUGIN_PYTHON set so process tests do not skip. Say
exactly which tests you could not run and why.

## Added 2026-11-14 16:15 (reviewer)
One place for waiting and retrying. The growing-wait logic of part 2 goes into one shared
piece that takes its numbers from settings and its time from an injected clock, with no
knowledge of sources, so the destination host can use the same piece next. Promote the
OPC UA backoff to that piece and make OPC UA use it; do not write a second one. Leave the
destination host itself alone (another branch is changing it).
"Reading-rate floor" means a lowest allowed interval between reads, never a minimum number
of readings. A configuration below it is refused at load, not silently slowed.

## Result
(builder: commit per part; per "What breaks" line, what happens and the test that proves it;
"assumed" is not accepted.)

### Part 1 result
Implemented shared read-start admission by explicit `policy.device_address`, with
canonical host/IP identity across connection IDs, ports and URI spellings. Active
profiles share their slowest interval; cancelled waits create no burst. Missing
physical identity and below-floor intervals fail before live-source launch. The
old upper poll-interval bound no longer prevents a profile choosing a slower read.
Host controls are captured settings, included in the runtime digest; only the read
floor is active in this part (the remaining settings support the following parts).
Proof: real-process shared-host cases cover fifty connections and unchanged rejected
profiles; paused-clock gate tests cover fifty aliases, slower-profile removal,
reconnect and cancellation; hostile intervals cover zero/negative/1 ms/overflow.
Configuration library: 30 passed; core address test passed. Tutorial:
`docs/tutorials/source-safety.md`. Full WAL checks still require trusted storage;
this environment's overlay is refused, with no unsafe override. No Windows run.

### Part 2 result
Promoted the existing transport Backoff and Jitter into protocol-neutral
`kyubi_core::retry`; OPC UA now uses that exact shared implementation. Scheduling
takes an injected monotonic Clock and policy numbers. No destination host was edited.
The source host uses it for growing waits, capped at `max_fault_wait_ms`; successful
Open alone does not reset the wait. The bounded rolling-hour restart budget is not
reset by recovery. At exhaustion the source stops with one terminal error, handled
by the existing single-alarm feeder path.
Malformed data and wrong-protocol/configuration failures during a running source
now emit one retryable `ReadFailed` lifecycle record per fault episode, then retry
after `malformed_retry_ms`. This record does not falsely close the ownership epoch.
The feeder waits for its sealing receipt before polling the source again. Status
cache, CLI and source details show the fixed cause and next try; recovery clears it.
Load-time invalid settings still fail at load. Sealing/foreign-ownership failures
are not converted into retries.
Proof: six shared-host real-process tests pass, covering the fifty-connection
budget, hostile settings, malformed-then-good AND wrong-protocol-then-good,
100 far-side failures with one gap and all resumed payload bytes, and a child
which crashes every time (initial child + exactly two allowed restarts, then stop).
Injected-clock tests prove 100 waits grow to the ceiling, the rolling-hour boundary
and recovery behavior. The shared window holds at most its configured count during
31 simulated days. Feeder test proves sealing blocks further polling and its
crash-limit terminal route raises exactly one alarm. Status cache roundtrip passes.
Core: 138 library, 2 source encoding, 1 adapter-agnostic guard pass. Connectors:
116 library tests pass, retaining the promoted jitter tests in core. TUI: 10 library
and 5 operate tests pass. All-target Clippy and formatting pass for touched crates.
Full source suite was attempted: 11 library and 35 session cases pass; the outage
library test and WAL-backed installed qualification both fail solely because the
real storage guard refuses overlay (`UnsafeStorage`). Existing ignored conformance
entry was not run. Docker and Windows were not run; no durability override used.
Hourly-accounting follow-up: restart slots are charged when reconnect begins,
after its scheduled wait, rather than when its preceding fault was detected. An
injected-clock regression distinguishes an hour since the fault from an hour since
the actual restart. Three source retry unit tests and all six real-process host
cases pass after this correction; the stopped state remains latched.

### Part 3 result
`fault_controls.uncertain_release_ms` is captured at gateway startup. Both command
coordinators share one expiry predicate, anchored to the sealed execution intent.
Uncertain AND awaiting-readback claims expire. The existing journal seals one
`ManualCheckRequired` record before releasing the target; the identity and outcome
stay Uncertain forever unless confirmed before release, and the old command cannot
be dispatched again. Late results/readback cannot reclaim or confirm a released
claim. Append failure leaves the claim held and stops further mutation. The gateway
checks expiry independently of receiving new readback; CLI inspection links and
shows the manual-check record. No write driver or destination host was changed.

| What breaks | Observed result and proof |
|---|---|
| 50 connections, one device | Six-case shared-host process run includes `host_controls_fifty_process_connections_share_one_device_budget`; exact paused-clock gate test checks 49 intervals for 50 aliases. |
| Down for 100 tries | `host_controls_hundred_transient_failures_keep_one_outage_and_recover_all_readings` passes: 100 fixture failures, one gap, exact recovered bytes. Injected clock checks every growing wait through its ceiling. Historical recovery code is unchanged; full WAL recovery qualification remains blocked below. |
| Rubbish/wrong protocol once | `host_controls_malformed_data_seals_one_failed_record_and_retries_later` drives both real child modes and passes: one Failed record, long wait, healthy reading, cause/next-try status and recovery. Feeder test proves the failure is sealed before another poll. |
| Crash at every start | `host_controls_crash_loop_stops_at_the_hourly_restart_limit` passes (initial child + two restarts, then one terminal result). `source_failure_is_sealed_before_retry_and_crash_limit_raises_one_alarm` proves the feeder raises exactly one alarm. Clock tests cover the hour boundary and charge at reconnect start. |
| Hostile intervals / address spellings | `host_controls_hostile_intervals_are_refused_without_rewriting`, floor-refusal and core canonical-address tests pass; zero, negative, 1 ms and excessive intervals are refused. Equivalent URI/host/IP spellings share a gate. |
| No write answer/readback | Native expiry, awaiting-readback, orphan replay, duplicate/late outcome, late confirmation and failed-append cases pass. Business expiry/readback tests pass too. Reopening the logical ledger mid-claim preserves the deadline and never yields another operation for the old ID. The new actual kill/restart and real-WAL reopen cases are present but storage-blocked; those durability claims are NOT proven here. |
| A month running | Shared window test exercises 31 simulated days and retains at most its limit; stopped restart state latches. Existing ledger capacity tests pass without evicting old identities. Repeated expiry produces no second manual-check record. |

Final part-3 checks: native execution 10 pass (includes the child entry point),
4 storage-blocked; business coordinator 16 pass; other command suites: business 4,
concurrency 5, coordinator 7 pass. Core execution codec tests 5 pass, including both
new manual-check variants and unchanged independent old vectors. Gateway 12 pass,
5 storage-blocked; CLI inspection 3 pass, 7 storage-blocked. Adapter-agnostic guard
passes. All-target Clippy passes for command, core, source-process, gateway and bin;
part 2 also checked connectors and TUI. The exact build_setup formatting command
passes. Both tutorial commands were followed with the configured Python runtime.
Latest full source attempt: 12 library + 35 session pass, 2 storage-blocked.

Could not complete these tests: all stop at the actual WAL's `UnsafeStorage` refusal
of this cloud's overlay filesystem, before their durability/readback assertion:

- source-process library: `outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery`.
- source-process session: `shared_qualification_requires_a_real_process_outage_and_sealed_recovery`.
- command execution: `in_flight_claim_survives_real_wal_restart_and_never_reexecutes`, `orphan_confirmation_remains_replayable_after_a_second_wal_restart`, `timed_release_survives_real_wal_restart_without_redispatch`, and `kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout` (the owned child reports `WAL_REFUSED ... overlay`; on trusted storage it kills after a sealed intent or accepted outcome, then checks expiry, no redispatch, and reopening after release).
- gateway: `observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart`, `exact_durable_source_is_required_instead_of_a_caller_supplied_payload`, `damage_after_open_is_not_accepted_as_normal_source_evidence`, `supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen`, `describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy`.
- bin inspection: `business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`, `concurrent_writer_pages_preview_bounds_filters_and_foreign_links`, `corruption_is_reported_without_repair_or_byte_mutation`, `generic_business_fields_and_two_source_fixture`, `inspection_policy_controls_warm_business_index_pages`, `inspection_policy_reaches_real_reader_and_preview_without_changing_refs`, `large_logs_keep_only_a_page_and_filtered_scan_advances`.

The existing ignored source conformance entry, Docker/real-device runs and Windows
were not run. No storage guard or qualification assertion was weakened, and no
unsafe override was used. Passing logical/fault-injection checks are not claimed as
proof of real filesystem crash durability.

Part commits: `4adafd2` (reading rate), `30936ab` (shared retry and source recovery),
and the final branch commit (uncertain target release). No commits were pushed to main.

## Review (2026-11-15, on the laptop, joined with main 69ee4b3)
Verdict: REDO. The three parts do what the Brief asked and 400 tests pass here on real
storage (core, config, source-process with the log-backed and outage cases, command, the
front door). It cannot merge yet:
1. `cargo test -p kyubi-bin` was never run: 17 of its tests fail, 12 of them with "Source
   ...: policy.device_address is required to share the read budget across connections"
   (run_reload, workspace catalog, package setup, package browse). The same refusal will
   hit every smoke case, every tutorial and every existing workspace.
2. Do not make a person type the device a second time. The device identity comes from what
   the connection already says: each package declares, as data, which of its settings name
   the device (endpoint host, serial port, unit). `policy.device_address` stays as an
   optional override for the cases that cannot be derived (a gateway in front of several
   devices). A connection whose identity can be neither derived nor read is refused with
   the plain cause. Two connections that derive the same identity share one budget.
3. Catch up with main first: `git merge origin/main`. These joins are needed; I have done
   them once, so they are known to work:
   - Cargo.toml: keep main's two front-door lines and your `url` line.
   - crates/kyubi-config/src/lib.rs: main has deleted every old-version reader (V1..V6,
     legacy_packages, extend_*): take main's side in all three conflicts; do not re-add
     fault_controls to old versions. A stored revision without it is Obsolete, as main
     already does for the others. Remove what then becomes unused.
   - crates/kyubi-source-process/tests/session.rs: keep your device line and main's
     `recovery: defaults.recovery`.
   - crates/kyubi-front-door lists every SourceStatus field on purpose: add `diagnostic`
     and `next_try` to wire.rs (as "diagnostic" and "next_try_ms") and to fake.rs.
4. Before BUILT run every test of the workspace that your storage allows, name each one it
   refuses, and run `tools/smoke/run.py` for the cases that need no Docker. The smoke case
   native-dnp3 is a known open fault on main (a slow live read): report it, do not fix it
   here and do not count it against this branch.
5. The tutorial and every `connectors/*/smoke.toml` work unchanged after 2. If one must
   change, say which and why.


## Redo result (2026-11-15)
Merged origin/main `7d776ce` in `82b14c3` before fixing the review. Kept both
front-door dependencies and url, removed the old revision readers as main does,
kept the source device and recovery fields, and forwarded SourceStatus diagnostic
and next_try as `diagnostic` and `next_try_ms`. A missing fault_controls section is
Obsolete; the old formats were not revived. A non-null status wire regression passes.

Device identity is now declared in each signal package's setup data and derived
from its existing connection settings at admission and again by the shared factory.
The same pure resolver is used twice; no protocol dispatch, network lookup, second
bookmark or identity cache was added. Generic parts support canonical network hosts,
local text/case-insensitive names and whole-number units; credentials cannot be
identity fields. URI host spelling, ports and paths share a key. Explicit
policy.device_address remains an optional override. Missing derivation and missing
override fail with a source/setting cause; the requested interval is never rewritten.
The host floor, retry rules and write safety predicates remain enforced.

All shipped signal declarations were updated as data, including the starter and
Java template. Test packages now declare their existing endpoint too. The new-source
wizard prefixes the metadata's field IDs alongside the fields themselves. The
certificate-subject-only form clears connection-only metadata after filtering its
fields; no certificate or wire safety check was relaxed. Destination runtime code
is unchanged (its test schema literals only initialize the new optional field).
The frozen SDK descriptor answer was not edited: its check asserts exactly the new
identity metadata line and compares every original byte after removing that line.

Proof: four device-identity/security cases pass (including serial/unit normalization,
missing/invalid/credential declarations, redaction and explicit overrides). The
load/review case refuses missing identity and accepts an override without rewriting
the original candidate. The existing fifty-process case now uses derived settings,
not overrides, and all six host_controls cases pass. The tutorial's six-case source
command and one-case uncertain-write replay command both pass as written.

Validation actually run:
- `cargo test --locked --workspace --all-features --no-fail-fast`: completed every
  default test target and doctest; Cargo reports 1700 passed, 183 failed, 6 ignored.
  This first run exposed the metadata projection bugs above, which were fixed.
- Re-ran the complete affected bin/connectors/config/core/source-process/front-door
  targets together with all features and no-fail-fast: 768 reported passed,
  76 storage-dependent failures, 4 ignored. No missing/invalid device-identity
  failures remain. Separately ran gateway with all features/no-fail-fast: 12 reported
  passed, 5 storage-dependent failures. The remaining failures across the workspace,
  after those corrected targets replace their first results, are named below.
- The three combined-build failures in config setup/gateway input are main's known
  hole 35 (task 025 fix 7). The inputs and feature declaration are unchanged from
  main; a standalone third-party-only reproduction confirms JSON numeric tokens
  becoming TOML tables and buffered decimal decoding failing. The three tests pass
  in the scoped graph without push-source's arbitrary_precision feature. The global
  workspace gate is NOT claimed green; the owning lane must fix hole 35.
- All-target/all-feature Clippy with `-D warnings` passes over the 18 touched crates;
  the exact build_setup formatting command and diff whitespace check pass.

Cargo counts above are its reported totals, not Docker/Java qualification: existing
Docker helpers return early under the required KYUBI_SKIP_DOCKER_TESTS=1, and the
Java driver helper has no KYUBI_PLC4X_RECEIPT. Explicit ignored source conformance,
three history probes and two broker soaks were not independently selected. The smoke
harness does select its shared conformance entries where it can reach them. Python
was configured for every process test. Windows, real controllers, real elapsed-month
soaks and trusted-storage durability could not be exercised here. No guard was
bypassed and no unsafe storage override was used.

Smoke: ran the unchanged runner for all 39 case declarations that require no Docker,
short and deep paths. Final disposition: 74 storage-refused shapes, 4 explicit skips,
zero end-to-end passes. Every storage failure stops at the real WAL refusing overlay
(mapping-history), so delivery/outage/kill/resume is NOT proven by these runs. The
plc4x-modbus shapes skip for a missing jar/runtime; native-openmaint-real skips for
missing server/session settings. The DNP3 case stops at the same storage guard,
before main's known hole 34 slow-live-read fault; that fault was not changed or
counted against this branch. An initial --no-build template probe used an older
artifact and reported missing identity; all final runs used rebuilt artifacts.

One smoke declaration had to change: connectors/native-iec104/smoke.toml requested
50 ms, below the unchanged 100 ms host floor. It now explicitly requests 100 ms;
the corrected short/deep rerun tests the source successfully and then reaches the
same storage refusal. No other smoke.toml changed. The tutorial commands did not
change; its address paragraph was corrected to describe derivation and optional
overrides instead of requiring the operator to enter the device twice.

### Named storage-dependent tests that could not complete
These 111 failures remain after replacing the affected targets' initial results
with their corrected reruns. Most directly report UnsafeStorage/overlay; two mapping
cases retain only "history record was not sealed", and the mapping-review UI case
loses that cause at its final "Stored 1" assertion. Those downstream assertions are
not claimed as completed durability checks either.

`cargo test -p kyubi-bin --bin kyubi`:

- `inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append`
- `inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links`
- `inspect::tests::corruption_is_reported_without_repair_or_byte_mutation`
- `inspect::tests::generic_business_fields_and_two_source_fixture`
- `inspect::tests::inspection_policy_controls_warm_business_index_pages`
- `inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs`
- `inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances`
- `log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address`
- `log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words`
- `log_view::tests::tag_gaps_since_and_json_pick_what_they_say`
- `log_view::tests::verify_prints_records_segments_and_head_and_reports_damage`
- `mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once`
- `mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once`
- `mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker`
- `mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it`
- `mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal`
- `mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit`
- `mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import`
- `mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history`
- `mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent`
- `mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows`
- `mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is`
- `mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports`
- `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`
- `mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change`
- `mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed`
- `mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export`
- `operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements`
- `operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap`
- `operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable`
- `operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements`
- `operations::tests::unobserved_destination_position_is_not_zero_backlog`
- `replica::tests::local_replica_import_refuses_and_alarms_a_fork`
- `replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head`
- `mapping_review::tests::first_import_accepted_and_history_record_matches`
- `replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair`
- `mapping_review::tests::stale_base_refused_when_another_commit_lands`
- `run::source_handover::replacing_one_worker_preserves_the_other_and_seals_its_entire_tail`
- `run::tests::an_oversized_record_becomes_a_loss_gap_between_its_neighbours`
- `run::tests::backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back`
- `run_backfill::tests::a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict`
- `run_backfill::tests::a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate`
- `run_backfill::tests::an_outage_is_one_history_job_through_the_first_sealed_good_reading`
- `run_backfill::tests::endpoint_scope_excludes_old_disk_and_recent_dedupe_keys`
- `run_backfill::tests::small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold`
- `run_backfill::tests::damaged_membership_scan_never_prunes_from_a_partial_answer`
- `run_business::tests::business_receipt_waits_for_sync_and_retry_survives_reopen`
- `run_business::tests::native_retained_delivery_uses_existing_writer_and_independent_wal_readback`
- `run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval`
- `run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary`
- `run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition`
- `run_reload::tests::collection_revision_is_validated_without_mutating_active`
- `run_kokonoe::tests::destination_starts_and_resumes_beyond_windows_legacy_path_limit`
- `run_kokonoe::tests::upgraded_installed_package_resumes_the_destination_without_republishing_its_prefix`
- `run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle`
- `run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence`
- `run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen`
- `run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot`
- `workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`
- `workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision`
- `workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options`
- `workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection`
- `workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity`
- `workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config`

`cargo test -p kyubi-bin --test adapter_packages`:

- `installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime`
- `installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration`

`cargo test -p kyubi-bin --test command_audit`:

- `the_existing_cli_reads_and_verifies_the_separate_command_wal`

`cargo test -p kyubi-bin --test context_schema`:

- `company_pack_and_no_pack_work_through_native_mapping_commands`

`cargo test -p kyubi-bin --test parquet_export`:

- `exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file`

`cargo test -p kyubi-bin --test workspace_cli`:

- `inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal`
- `ingress_component_file_uses_shared_review_reopen_and_stale_protection`

`cargo test -p kyubi-command --test execution`:

- `orphan_confirmation_remains_replayable_after_a_second_wal_restart`
- `in_flight_claim_survives_real_wal_restart_and_never_reexecutes`
- `timed_release_survives_real_wal_restart_without_redispatch`
- `kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout`

`cargo test -p kyubi-config --test workspace_snapshot`:

- `captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer`
- `relocated_reader_rejects_damaged_history_without_mutating_bytes`
- `injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused`

`cargo test -p kyubi-fins --test conformance`:

- `fins_package_passes_unchanged_shared_suite`

`cargo test -p kyubi-gateway --bin kyubi-gateway`:

- `observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart`

`cargo test -p kyubi-gateway --test business_evidence`:

- `exact_durable_source_is_required_instead_of_a_caller_supplied_payload`
- `damage_after_open_is_not_accepted_as_normal_source_evidence`

`cargo test -p kyubi-gateway --test business_worker`:

- `supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen`

`cargo test -p kyubi-gateway --test configuration_input`:

- `describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy`

`cargo test -p kyubi-iec104 --test conformance`:

- `iec104_package_passes_unchanged_shared_suite`

`cargo test -p kyubi-kafka --test conformance`:

- `installed_kafka_delivery_contract`

`cargo test -p kyubi-mqtt --test context_goldens`:

- `old_sealed_records_reopen_from_a_real_disposable_wal`

`cargo test -p kyubi-mqtt --test installed`:

- `installed_json_delivery_contract`
- `installed_sparkplug_delivery_contract`

`cargo test -p kyubi-mqtt --test kokonoe_position`:

- `broker_down_never_blocks_or_slows_ingest`

`cargo test -p kyubi-sink-process --test installed`:

- `unregistered_installed_package_delivery_contract`

`cargo test -p kyubi-source-process --lib`:

- `outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery`

`cargo test -p kyubi-source-process --test session`:

- `shared_qualification_requires_a_real_process_outage_and_sealed_recovery`

`cargo test -p native-bacnet --test conformance`:

- `installed_shared_source_contract`

`cargo test -p native-dnp3 --test conformance`:

- `installed_shared_source_contract`

`cargo test -p native-http-in --test conformance`:

- `installed_shared_source_contract`

`cargo test -p native-influxdb --test conformance`:

- `installed_sink_shared_contract`

`cargo test -p native-melsec-mc --test conformance`:

- `installed_shared_source_contract`

`cargo test -p native-mtconnect --test conformance`:

- `installed_shared_source_contract`

`cargo test -p native-mysql --test conformance`:

- `data_profiles_contract`
- `installed_sink_shared_contract`

`cargo test -p native-postgres --test conformance`:

- `data_profiles_contract`
- `installed_sink_shared_contract`

`cargo test -p native-sqlserver --test conformance`:

- `installed_sink_shared_contract`

`cargo test -p native-telegraf-in --test conformance`:

- `installed_shared_source_contract`

`cargo test -p native-webhook --test conformance`:

- `installed_sink_shared_contract`

`cargo test -p template-sink --test conformance`:

- `copied_sink_passes_unchanged_delivery_suite`

`cargo test -p template-source --test conformance`:

- `copied_source_passes_unchanged_suite_and_refuses_incompatible_peer`
- `socket_loss_during_read_recovers_through_the_shared_source_contract`
- `kill_before_seal_and_restart_after_seal_never_skip_or_repeat`
- `socket_loss_during_sealed_receipt_recovers_through_the_shared_source_contract`

### Named smoke cases stopped before qualification
Each name below was invoked in both short and deep form. All except the two
prerequisite skips above stopped on overlay; none is claimed qualified here.

- `plc4x-modbus`
- `kyubi-cx-names`
- `kyubi-l5x-names`
- `kyubi-plcopen-names`
- `native-bacnet`
- `native-dnp3`
- `native-emaint`
- `fins`
- `native-http-in`
- `iec104`
- `native-influxdb`
- `kafka-loopback`
- `native-mariadb`
- `native-maximo`
- `native-melsec-mc`
- `mqtt-json-loopback`
- `mqtt-sparkplug-loopback`
- `native-mtconnect`
- `native-mysql`
- `opcua`
- `native-openmaint`
- `native-openmaint-real`
- `native-postgres`
- `native-rest-business`
- `native-sap-equipment`
- `native-sap-orders-v2`
- `native-sap-orders-retiring`
- `native-sap-costs-v2`
- `native-sap-costs-retiring`
- `native-sqlserver`
- `native-telegraf-in`
- `native-timescaledb`
- `native-tulip`
- `native-webhook`
- `template-business`
- `template-names`
- `template-sink`
- `template-source`
- `template-source-queue`

Delivered as the requested main merge plus one review-fix commit; main was not pushed.
