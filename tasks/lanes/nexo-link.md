# Nexo, first piece: site identity, the outbound link, a verified copy, and the sites view
Status: BUILT (Review 1 fixed 2026-11-17, see "Fix for Review 1" at the end)

Branch: main-work/nexo-link, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/nexo-link.md and build it.`

## Brief
Goal: WANT item 5, first piece (owner 2026-11-16: "Nexo is a must, that's where it all comes
together"). Cloud-agnostic: nothing may depend on one cloud; AWS is only the first place
it is tried, later. Many plants send their sealed logs to one Nexo, which verifies
them and shows every site in one view.
Covers: site identity, the plant-to-Nexo link as a Kokonoe destination, Nexo's verified
per-site copy, enrolment of a box, the "sites" view through the front door. Does not cover:
the archive to S3 (next piece), cloud destinations fed from the copy, rules, Ask, the web
screen, AWS deployment templates (a later step), commands from the cloud.
Build on: kyubi-wal (sealing, hash chain, verified import and fork rejection already exist:
`kyubi replica import`), the egress host and its bookmark (the link is one more destination),
kyubi-security (certificates, the bounded reader), kyubi-engine-api and kyubi-front-door (the
Look group answers "sites"), docs/adr/0004 and 0042, WANT item 5, the edge/cloud decisions.
Decided with the owner:
- One program: Nexo is the same Kyubi binary in a central role chosen by settings, with no
  sources; no second codebase.
- The plant only calls out: HTTPS on port 443, mutual TLS, one certificate per box.
- Enrolment: Nexo issues a one-time code; the box sends it with its certificate request; a
  person in Nexo approves the box before any data is accepted; a box can be revoked.
- Every reading carries its site. The site id is set at enrolment; records written before
  belong to the box's own site, so old logs stay readable. No change that breaks reading an
  existing log.
- Nexo accepts a batch only if it continues that site's seal chain exactly; a gap, a fork or a
  changed record is refused and recorded, never patched.
Change:
1. Site identity in the record identity and in every destination's output, as data where it is
   a name (no fixed field names in shared code).
2. The link: an installed destination package (generic, no cloud vendor in shared code) that
   sends sealed records in order and moves its bookmark only on Nexo's confirmation.
3. Nexo role: receives, verifies, appends to a per-site copy on its own disk, confirms; keeps
   per-site status (last record, last contact, delay, refusals).
4. Enrolment and revocation, with every approval recorded with who and when.
5. Front door Look gains "sites": each site with its status; the same answer shape a single
   plant gives for itself, so one web screen serves both.
What breaks (each needs a test; the stress tool runs the link like any destination):
- load: 3 sites x 100,000 records into one Nexo: all arrive once, in order, per site.
- far side: Nexo down for a long time, slow, or restarting: the plant keeps sealing, resends
  from the bookmark, nothing lost or doubled; a site's delay is visible in Nexo.
- kill: the plant or Nexo killed mid-batch, many times: the copy still verifies.
- hostile: a forged certificate, a revoked box, a replayed old batch, a batch from site A
  claiming site B, a changed record, an oversized body: each refused and recorded.
- a month of running: per-site state is bounded; nothing grows without a limit in memory.
Settings, not code: Nexo address, certificates, limits, retry waits, site names.
Don't: open any inbound port at the plant; trust a batch before its chain checks; put AWS (or
any vendor) in shared code; build the archive or deployment here.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings;
`cargo test --workspace` (name every test your storage refuses); the no-Docker smoke; a
tutorial docs/tutorials/nexo-link.md: one Nexo and two plant boxes on one machine, enrol,
approve, send, see both sites, kill one link, watch it resume.

## Code rules for this piece (owner 2026-11-16, from the Rust guidelines audit)
All new code here follows these; the reviewer checks each:
- Errors are typed (enums or structs with Display and Error), never `Result<_, String>` or
  `Box<dyn Error>` in a public signature; keep the cause (`#[source]`/`#[from]`), never
  `map_err(|_| ...)`.
- Lint overrides are `#[expect(lint, reason = "...")]`, never a bare `#[allow]`.
- Every public type implements Debug (secrets redact, with a test); public fallible functions
  have a `# Errors` doc section, panicking ones `# Panics`.
- No blocking file or network work on async workers (`spawn_blocking` or an owned task).
- Time comes from one injected clock, never `SystemTime::now()` in logic.
- No glob re-exports and no re-exports of other crates' items; one public path per item.
- Numbers that are limits are settings or named constants with a comment saying why.

## Result
Implemented all five parts on `main-work/nexo-link`; never pushed to main.

- Site attribution is covered by new envelope seals and complete record identities. Legacy
  bytes/genesis remain unchanged and resolve to the original box. Captured `[edge] site`
  affects only subsequent seals. Configured JSON/SQL/context names, MQTT/Sparkplug, Parquet
  and sealed evidence outputs carry site; batch admission reserves its encoded bytes.
- `sealed-link` is a normal installed destination. It captures pinned public CA/certificate
  files and a private-key reference, calls out over HTTPS/443 with mTLS (loopback test ports
  are permitted), and confirms only the exact sequence/hash. The existing host owns retries
  and bookmarks. Authenticated idle contact updates contact status and observes revocation.
- `kyubi nexo --settings PATH` runs the same binary in a central role with no sources. One
  bounded owner continues accepted work through HTTP cancellation, uses the existing WAL
  importer for each original box chain, and persists bounded site status and human decisions
  in a quota-limited SQLite registry. Copy/registry exhaustion stops acceptance; no evidence
  is deleted or repaired. All registry/file work is off async workers; time is injected.
- One-use invitations are stored only as hashes. A verified public CSR captures the site
  boundary; a human token must approve it before a box certificate can import data. Approval
  and revocation retain actor/time. A box certificate grants no human administration.
- Front-door `Look::Sites` and local `kyubi --config PATH sites` share the bounded page shape:
  site, original log, durable head, last contact/reading time, age, refusal count and revocation.
  Local observation opens no listener. Cursors/item/byte limits are tested. Quiet source time
  is included in delay; it is not claimed to measure an unknowable remote source head.

Validation (Rust 1.99.1 exactly, rustfmt/clippy installed, Docker tests disabled):
- Build preflight, `cargo fmt --check`, and clippy `--all-targets -- -D warnings` on all touched
  crates pass. No new external package/version was added to Cargo.lock.
- `cargo test --workspace --no-fail-fast` completed: its initial run reported 1,794 passed,
  130 failed and 37 ignored. The 15 non-storage compatibility/test failures were corrected
  and their targets rerun: architecture 15/15; codec properties 19/19; MQTT JSON goldens 28/28
  and Sparkplug 7/7; Influx retry/confirmation/context checks 5 pass (its disk contract is
  refused); wrong-seal HTTP confirmation now refuses delivery and closes that session.
  Remaining disk-dependent tests are named below, including three masked mapping-history
  assertions. The full workspace is not claimed green on overlay storage.
- `site_is_sealed_without_rewriting_legacy_evidence` and
  `enrolled_site_survives_restart_without_rewriting_earlier_records` pass. The latter uses
  the existing controlled fault-storage fixture; it is not a production disk-durability claim.
- Central tests: `three_sites_100000_each_arrive_once_in_order_through_verified_import`
  verifies 300,000 originals once/in order at one owner using the shared verified-memory
  import fixture. `restart_mid_batch_and_month_of_contacts_keep_one_bounded_site_state`
  proves retry/restart and 31 days of injected contacts without growing per-site collections.
  `hostile_batches_revocation_and_one_time_enrolment_are_refused_and_recorded` covers
  changed bytes, gaps/forks, old replay, claimed site, revocation and invitation reuse.
  `invitation_expiry_and_full_decision_quota_preserve_existing_audit` proves expiry,
  capacity refusal, hashed-only invitation storage and retained actor/time. All four pass.
- Installed TLS tests pass: `installed_link_mtls_confirmation_outage_and_reconnect_keep_exact_evidence`,
  `successful_http_with_wrong_seal_never_confirms_delivery`, and
  `tls_forgery_cross_site_revocation_and_oversized_body_are_refused`. They exercise the real
  installed process, slow/interrupted confirmation, exact retry, the HTTP sites response,
  TLS forgery, absent certificate, cross-site claims, revoked credentials, oversized body,
  wrong seal and persisted refusal counts. A current-tail repeat is accepted for a lost
  confirmation; an older completed batch is refused.
- Shared certificate proof/key-match/issuer-lifetime and secret Debug tests pass; the
  front-door suite passes 19/19; local sites/central-role tests pass 2/2. Smoke tooling unit
  tests run 33: 32 pass and one existing platform skip. The disposable Python fixture passes
  two-box OpenSSL CSR enrolment, human approval, site capture, mTLS hello, sites and revoke
  against the shipping binary, without opening a WAL copy.
- The shared installed destination contract and actual WAL restart test are present and
  run, but refused by UnsafeStorage. `sealed-link/short`, `sealed-link/deep`, and the
  two-plant repeated central/plant hard-kill rehearsal reach the unchanged overlay guard
  at mapping-history creation. Disk crash recovery and the full stress recipe must run
  on the laptop; memory/TLS checks do not substitute for that evidence.
- Full no-Docker smoke: 74 short/deep executions were refused by the overlay WAL guard;
  28 executions were skipped for declared prerequisites, plus three OPC UA stress cases
  skipped for missing asyncua. Two stress cases initially lacked Toxiproxy; its pinned
  2.13.0 binary was downloaded and SHA-256 verified, then both stress cases were rerun.
  Both stress cases reach the same mapping-history storage refusal. Disk stress/crash
  checks remain laptop work, not a claimed cloud pass.

Tutorial: `docs/tutorials/nexo-link.md`; disposable real central/two plants, enrol/approve,
inspect sites, repeated plant/central hard kills and resumed verification. Shared smoke/stress
process/install/counting tools are reused. The smoke helper can capture bounded generated
fixture credential files and keep a nested fixture process in its owning group; no test keys
are committed. Public errors retain causes, secret Debug is tested, and the storage guard,
pinned toolchain and existing evidence/credential stores were not changed.

### Laptop storage reruns
The following tests were explicitly refused by the existing storage guard (`UnsafeStorage`
or its displayed “overlay … not trusted with durability” cause). Run on an admitted local
filesystem without an unsafe-storage override. Groups give the exact Cargo target arguments;
each following line is a test name.

`-p kyubi-bin --bin kyubi`

```text
inspect::tests::business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append
inspect::tests::concurrent_writer_pages_preview_bounds_filters_and_foreign_links
inspect::tests::corruption_is_reported_without_repair_or_byte_mutation
inspect::tests::generic_business_fields_and_two_source_fixture
inspect::tests::inspection_policy_controls_warm_business_index_pages
inspect::tests::inspection_policy_reaches_real_reader_and_preview_without_changing_refs
inspect::tests::large_logs_keep_only_a_page_and_filtered_scan_advances
log_view::tests::last_n_shows_the_newest_with_value_quality_and_the_exact_source_address
log_view::tests::live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail
log_view::tests::rejected_workspace_labels_cannot_fall_back_to_shipped_words
log_view::tests::tag_gaps_since_and_json_pick_what_they_say
log_view::tests::verify_prints_records_segments_and_head_and_reports_damage
mapping_commit::tests::a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker
mapping_commit::tests::recovery_after_a_crash_before_activation_completes_the_import_once
mapping_commit::tests::recovery_after_a_crash_between_activation_and_the_audit_seals_it_once
mapping_commit::tests::recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it
mapping_commit::tests::stale_commit_cannot_stage_activate_or_write_history
mapping_commit::tests::the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import
mapping_commit::workspace_recovery::active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal
mapping_commit::workspace_recovery::interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit
mapping_import::tests::a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent
mapping_import::tests::a_workbook_is_imported_and_its_problems_use_the_headers_it_shows
mapping_import::tests::csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports
mapping_import::tests::each_stored_import_is_one_chained_history_record_and_nothing_else_is
mapping_import::tests::five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change
mapping_import::tests::the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export
mapping_import::tests::unknown_machine_types_and_measures_warn_and_are_proposed
operations::tests::configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap
operations::tests::roundtrip_fresh_stale_clock_skew_and_unavailable_measurements
operations::tests::slow_sampler_never_blocks_the_run_and_clean_stop_is_observable
operations::tests::storage_cache_is_additive_and_refuses_invalid_measurements
operations::tests::unobserved_destination_position_is_not_zero_backlog
replica::tests::local_replica_import_refuses_and_alarms_a_fork
replica::tests::replica_publish_and_import_stop_at_the_acknowledged_head
replica::tests::replica_startup_refuses_missing_acked_and_damaged_segments_without_repair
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
run_reload::tests::a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval
run_reload::tests::activation_waits_for_durable_ack_and_names_the_actual_raw_boundary
run_reload::tests::collection_revision_is_validated_without_mutating_active
run_reload::tests::context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition
run_reload::tests::context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle
run_reload::tests::readiness_timeout_is_sealed_and_retained_in_the_status_cache
run_reload::tests::unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot
run_sources::tests::declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence
run_sources::tests::previous_epoch_is_recovered_after_close_and_reopen
workspace::ui::package_setup_tests::package_new_connection_preparation_uses_declared_action_and_binds_identity
workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction
workspace::ui::package_setup_tests::package_settings_connection_validates_exact_draft_and_commits_audited_revision
workspace::ui::package_setup_tests::package_settings_disabled_channel_uses_its_own_schema_and_preserves_collection
workspace::ui::package_setup_tests::package_settings_pending_draft_is_preserved_and_applied_draft_rebases_only_read_options
workspace_context::tests::bootstrap_requires_existing_empty_storage_and_preserves_existing_config
```

`-p kyubi-bin --test adapter_packages`

```text
installed_destination_uses_existing_review_test_apply_and_export_without_engine_registration
installed_source_candidate_commits_exact_revision_and_rejects_stale_or_changed_runtime
```

`-p kyubi-bin --test command_audit`

```text
the_existing_cli_reads_and_verifies_the_separate_command_wal
```

`-p kyubi-bin --test context_schema`

```text
company_pack_and_no_pack_work_through_native_mapping_commands
```

`-p kyubi-bin --test parquet_export`

```text
exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file
```

`-p kyubi-bin --test workspace_cli`

```text
ingress_component_file_uses_shared_review_reopen_and_stale_protection
inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal
```

`-p kyubi-command --test execution`

```text
in_flight_claim_survives_real_wal_restart_and_never_reexecutes
kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout
orphan_confirmation_remains_replayable_after_a_second_wal_restart
timed_release_survives_real_wal_restart_without_redispatch
```

`-p kyubi-config --test workspace_snapshot`

```text
captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer
injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused
relocated_reader_rejects_damaged_history_without_mutating_bytes
```

`-p kyubi-fins --test conformance`

```text
fins_package_passes_unchanged_shared_suite
```

`-p kyubi-gateway --bin kyubi-gateway`

```text
observation::tests::readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart
```

`-p kyubi-gateway --test business_evidence`

```text
damage_after_open_is_not_accepted_as_normal_source_evidence
exact_durable_source_is_required_instead_of_a_caller_supplied_payload
```

`-p kyubi-gateway --test business_worker`

```text
supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen
```

`-p kyubi-gateway --test configuration_input`

```text
describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy
```

`-p kyubi-iec104 --test conformance`

```text
iec104_package_passes_unchanged_shared_suite
```

`-p kyubi-kafka --test conformance`

```text
installed_kafka_delivery_contract
```

`-p kyubi-mqtt --test context_goldens`

```text
old_sealed_records_reopen_from_a_real_disposable_wal
```

`-p kyubi-mqtt --test installed`

```text
installed_json_delivery_contract
installed_sparkplug_delivery_contract
```

`-p kyubi-mqtt --test kokonoe_position`

```text
broker_down_never_blocks_or_slows_ingest
```

`-p kyubi-nexo --lib`

```text
tests::wal_copy_preserves_site_chain_through_restart
```

`-p kyubi-sink-process --test installed`

```text
unregistered_installed_package_delivery_contract
```

`-p kyubi-source-process --lib`

```text
outage::tests::thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery
```

`-p kyubi-source-process --test session`

```text
shared_qualification_requires_a_real_process_outage_and_sealed_recovery
```

`-p native-bacnet --test conformance`

```text
installed_shared_source_contract
```

`-p native-dnp3 --test conformance`

```text
installed_shared_source_contract
```

`-p native-http-in --test conformance`

```text
installed_shared_source_contract
```

`-p native-influxdb --test conformance`

```text
installed_sink_shared_contract
```

`-p native-melsec-mc --test conformance`

```text
installed_shared_source_contract
```

`-p native-mtconnect --test conformance`

```text
installed_shared_source_contract
```

`-p native-mysql --test conformance`

```text
data_profiles_contract
installed_sink_shared_contract
```

`-p native-postgres --test conformance`

```text
data_profiles_contract
installed_sink_shared_contract
```

`-p native-sqlserver --test conformance`

```text
installed_sink_shared_contract
```

`-p native-telegraf-in --test conformance`

```text
installed_shared_source_contract
```

`-p native-webhook --test conformance`

```text
installed_sink_shared_contract
```

`-p sealed-link --test link`

```text
installed_link_passes_the_shared_destination_contract
```

`-p template-sink --test conformance`

```text
copied_sink_passes_unchanged_delivery_suite
```

`-p template-source --test conformance`

```text
copied_source_passes_unchanged_suite_and_refuses_incompatible_peer
kill_before_seal_and_restart_after_seal_never_skip_or_repeat
socket_loss_during_read_recovers_through_the_shared_source_contract
socket_loss_during_sealed_receipt_recovers_through_the_shared_source_contract
```

Three further mapping-history tests surface the outer “history record was not sealed” or
UI-success assertion instead of the underlying admission error. Their call path attempts the
same WAL append on overlay; they also remain laptop reruns (`-p kyubi-bin --bin kyubi`):

```text
mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree
mapping_review::tests::first_import_accepted_and_history_record_matches
mapping_review::tests::stale_base_refused_when_another_commit_lands
```

### Smoke storage reruns
These shared no-Docker smoke executions reached the same overlay guard (names include
the path-length case). Failed disposable evidence was retained by the shared runner.

```text
kyubi-cx-names/short
kyubi-cx-names/deep
kyubi-l5x-names/short
kyubi-l5x-names/deep
kyubi-plcopen-names/short
kyubi-plcopen-names/deep
native-bacnet/short
native-bacnet/deep
native-dnp3/short
native-dnp3/deep
native-emaint/short
native-emaint/deep
fins/short
fins/deep
native-http-in/short
native-http-in/deep
iec104/short
iec104/deep
native-influxdb/short
native-influxdb/deep
kafka-loopback/short
kafka-loopback/deep
native-mariadb/short
native-mariadb/deep
native-maximo/short
native-maximo/deep
native-melsec-mc/short
native-melsec-mc/deep
mqtt-json-loopback/short
mqtt-json-loopback/deep
mqtt-sparkplug-loopback/short
mqtt-sparkplug-loopback/deep
native-mtconnect/short
native-mtconnect/deep
native-mysql/short
native-mysql/deep
native-openmaint/short
native-openmaint/deep
native-postgres/short
native-postgres/deep
native-rest-business/short
native-rest-business/deep
native-sap-equipment/short
native-sap-equipment/deep
native-sap-orders-v2/short
native-sap-orders-v2/deep
native-sap-orders-retiring/short
native-sap-orders-retiring/deep
native-sap-costs-v2/short
native-sap-costs-v2/deep
native-sap-costs-retiring/short
native-sap-costs-retiring/deep
native-sqlserver/short
native-sqlserver/deep
native-telegraf-in/short
native-telegraf-in/deep
native-timescaledb/short
native-timescaledb/deep
native-tulip/short
native-tulip/deep
native-webhook/short
native-webhook/deep
sealed-link/short
sealed-link/deep
template-business/short
template-business/deep
template-names/short
template-names/deep
template-sink/short
template-sink/deep
template-source/short
template-source/deep
template-source-queue/short
template-source-queue/deep
```

The repeated-kill tutorial rehearsal also stops at that guard before any crash cycle.
After installing the pinned Toxiproxy prerequisite, rerun these shared stress cases on the
laptop as well:

```text
sealed-link-store-forward/short
template-store-forward/short
```

## Review 1 (2026-11-17, on Windows, real storage, merged with main 4d6476d)

fmt and workspace clippy pass. `cargo test --workspace` (no Docker): two targets fail.

1. FAULT, yours: `cargo test -p sealed-link --test link`,
   `installed_link_passes_the_shared_destination_contract` fails every run (4 of 4). On the
   cloud it never ran (refused by UnsafeStorage), so it was never proven. With fix A it
   reaches the shared refusals contract and fails in `refusals` at `drive(...).unwrap()`:
   `Link response failed: HTTP destination refused the request with status 400 Bad Request`.
   The far side refuses every 100th record; the link turns that into a failure of the whole
   request instead of a per-record refusal that is set aside, counted and resent like every
   other destination. Make the link pass the shared contract unchanged on real storage, and
   say in Result how you ran it (a real disk, not overlay).
2. Not yours: `kyubi-mqtt --test kokonoe_position` `broker_down_never_blocks_or_slows_ingest`
   failed once in the full run ("ingest slowed: 1.27 s vs 166 ms") and passes alone 2 of 2.
   The reviewer follows it up on main (races are faults); do not change it here.

Decision on item 1 (reviewer, agreed 2026-11-17): a verified copy may never have holes, so
Nexo stays strict and does not hold batches after a hole. The link declares itself an ordered
destination ("a refusal stops it"). Change the shared contract only by adding that declared
mode: such a package must stop on a refusal with one alarm naming the record and the cause,
send nothing after it, and continue exactly from the refused record once it is accepted
(nothing lost, doubled or reordered); every other package keeps running the contract
unchanged. Show both in tests on real storage.

First merge origin/main into this branch. Fix A is on main: `assert_private` failed on
Windows because the Nexo registry's held `registry.lock` is locked whole (OS error 33); it
now accepts a locked file only when it is empty.

## Fix for Review 1 (2026-11-17)
Merged origin/main (fix A) first. Cause of item 1: the contract's failing `unwrap` was the
session open, not the refusal. The link fixture enrolled only one box log, so Nexo refused
(400) every other log the contract opens. Once those were enrolled, the gap after a set-aside
record and two more clashes with "no holes" showed up. They are handled as decided:
- The ordered mode is data: `ordered = true` in the link's `delivery.toml` (a new optional
  delivery policy field; absent means false). The host stops on the first refusal: one alarm
  naming the record and the cause, nothing set aside or sent after it. `resend` lifts the
  stop and delivery continues from that record.
- The link reports Nexo's 400 on an import as a refusal of the batch's first record, so a
  batch the copy cannot continue (gap, hole, foreign claim) stops the link instead of
  retrying forever.
- Shared contract, ordered branch only (owner-approved): `refusals` runs `ordered_refusal`
  (1,000 records, record 500 refused: stop, one alarm on 500 with its cause, only 1-499
  confirmed, restart keeps the stop with no second alarm, after resend all 1-1,000 arrive once
  in order). In `bookmarks`, the first case's "continue after 4" on a log Nexo has never seen
  stops with an alarm on record 5 and nothing confirmed; the person then picks the start of
  the log. Every other package runs the contract unchanged.
- Link fixture only: each log the contract opens is invited, enrolled and approved with its
  own box certificate. The shipped-size load case gets its own Nexo, because the second load
  case reuses the log name with different records, which one Nexo rightly refuses as a replay.

How it was run: Linux, ext4 on a block device (`/dev/vda`, not overlay; the WAL storage guard
was left on), Rust 1.99.1, CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2, KYUBI_SKIP_DOCKER_TESTS=1,
KYUBI_TEST_PLUGIN_PYTHON set. Passed: `cargo test -p sealed-link --test link` 4/4 including
`installed_link_passes_the_shared_destination_contract` (ordered path);
`-p kyubi-sink-process` (all targets, including the fake installed package's contract) and
`-p template-sink` (non-ordered path, contract unchanged); `-p kyubi-core`,
`-p kyubi-nexo`. `cargo fmt --check` and clippy `--all-targets -D warnings` on kyubi-core,
kyubi-sink-process and sealed-link pass. Not rerun here: the full workspace and the Windows
laptop storage list above. Item 2 (MQTT timing) not touched, as asked.
Tutorial: one line added on the stop and `kyubi kokonoe resend`.
