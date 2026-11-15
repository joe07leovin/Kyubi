# Sources and writes that cannot hurt a machine or get stuck
Status: REDO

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
