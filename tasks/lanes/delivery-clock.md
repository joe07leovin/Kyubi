# Delivery contract on a test clock
Status: BUILT (owner 2026-11-20: "we are testing from yesterday night")
Owner 2026-11-20: conformance-load.toml gets two profiles, "affected" (10,000 backlog) and
"nightly" (the full 100,000); same cases and checks in both; the affected run uses "affected",
the nightly full run uses "nightly". Owner, later the same day: the affected profile also
shrinks the refusal load (2,000) and the small-batch backlog (1,000); nightly keeps 10,000 and 4,000.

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

Second build pass, on Linux with an ext4 disk (the log accepts it; the first pass had overlay).
Times below are from this 4-core container, not the laptop.

Commit: see the branch head ("Delivery contract on the test clock: far sides keep real time").
Changed, on top of 5e2ba07 (the kit runs on Tokio's runtime clock, which the host already uses for
pacing, retry waits and the supervisor; no kyubi-core change and no clock port is needed there):
- conformance.rs `Slow`: a far side whose time fits inside the deadline now gets the batch at once
  and holds the confirmation until its time has passed. One that cannot fit still never receives it.
  On the test clock the old order (wait, then send) left a package only `deadline - far side` of
  real time for its own round trip. Kafka's idempotent producer needs its producer id on a fresh
  session, so record 1 was never confirmed in 5 tries. The real clock hid this because the producer
  started up during the real 600 ms wait. Same cases, same checks.
- sealed-link test fixture: Nexo and its front door run on their own runtime. They shared the
  host's paused clock, so the far side's time jumped with the host's and the resend after the cut
  turn was refused ("does not continue the verified copy"). The far side now keeps real time.

Third pass (owner decisions above): conformance-load.toml holds two named profiles. Both run
the same cases and the same checks; only the sizes differ.

| Size | affected | nightly |
| --- | ---: | ---: |
| shipped-batch backlog behind the outage | 10,000 | 100,000 |
| small-batch backlog | 1,000 | 4,000 |
| refusal load (every 100th refused and set aside) | 2,000 | 10,000 |

The time limits are the same in both profiles. `KYUBI_CONTRACT_LOAD` names the profile; without
it a run uses the file's `default` (`affected`), so the affected run needs no setting. An unknown
name is refused with the known list, never replaced, and so is a refusal load that is not a whole
number of hundreds. The nightly workflow (chaos.yml) sets `KYUBI_CONTRACT_LOAD=nightly`; the
laptop's nightly full run must set it too.
Tests: `load_profile_tests::affected_and_nightly_differ_only_in_their_sizes`,
`load_profile_tests::an_unknown_or_hostile_profile_name_is_refused` (empty, wrong case, path,
command text, 64 KiB name), `load_profile_tests::a_refusal_load_that_is_not_whole_hundreds_is_refused`.

Check output (final code, this container):
- Real-time run on the nightly profile, as the nightly workflow runs it: pass, 72.1 s.
- 20 runs in a row of `unregistered_installed_package_delivery_contract` on the affected profile:
  20/20 pass, 7.7 to 8.3 s. (Second pass, full sizes: 20/20 pass, 41.9 to 46.9 s.)
- Kit unit tests (clock, load profiles) pass. Affected run: see "Affected proof" below.

Per-copy times on the test clock, both profiles, one clean run each (real clock where measured
in the second pass, at full sizes):

| Copy | affected | nightly | real clock |
| --- | ---: | ---: | ---: |
| kyubi-sink-process unregistered_installed_package_delivery_contract | 7.9 s | 38.7 s | 74.9 s |
| template-sink copied_sink_passes_unchanged_delivery_suite | 25.6 s | 104.1 s | - |
| sealed-link installed_link_passes_the_shared_destination_contract | 40.0 s | 73.6 s | 108.3 s |
| kyubi-sql-sink site_keys_load_replay_and_trigger_refusal_use_shared_delivery (own 10,000-row load, not the profile) | 41.0 s | 41.7 s | - |
| native-mysql installed_sink_shared_contract | 44.6 s | 192.8 s | - |
| kyubi-mqtt installed_sparkplug_delivery_contract | 45.4 s | 117.9 s | - |
| kyubi-mqtt installed_json_delivery_contract | 46.2 s | 118.1 s | - |
| native-mysql data_profiles_contract | 50.1 s | 196.2 s | - |
| kyubi-mqtt installed_sparkplug_contracts_pass_with_templates_on | 54.0 s | 121.9 s | - |
| kyubi-kafka installed_kafka_delivery_contract | 56.1 s | 121.7 s | 157.1 s |
| native-postgres installed_sink_shared_contract | 59.8 s | 288.2 s | - |
| native-webhook installed_sink_shared_contract | 60.9 s | 272.6 s | - |
| native-sqlserver installed_sink_shared_contract | 61.9 s | 327.4 s | - |
| native-postgres data_profiles_contract | 63.2 s | 332.7 s | - |
| native-influxdb installed_sink_shared_contract | 68.6 s | 337.2 s | - |
| native-webhook data_profiles_contract (no matching webhook profile) | 0.0 s | 0.0 s | - |

On the affected profile, 11 copies are under 60 s here and 4 are 1 to 9 s over: webhook,
sqlserver, postgres profiles, influxdb. What is left is real delivery through each package to its
Python simulator, one round trip per row, plus fixture start-up. The waits are gone (outage 0.2 s
instead of 13.5 s on the real clock; slow 1.7 s instead of 15 to 19 s). The laptop's times may
differ from this 4-core Linux container; the reviewer's run decides.

Tests over 10 s in the affected run: every copy in the table except the empty webhook profile run,
for the reason above. In the same suites, the mqtt tests listed by the first pass (11-12 s each)
are real broker sessions and replays, not waits.

Load and security (rules 14): the cases and checks are unchanged. The sizes come from the profile
(table above). Nightly runs the full sizes, and the outage of 500 tries and the 50,000-wait month
are the same in both profiles. Each case still asserts what the destination received (once, in
order, nothing resent, set-aside counts, one alarm). The profile name is data from the
environment: it only selects a profile in a fixed table, and anything else is refused. There is no
new user path, so there is nothing to try (no tutorial).

Problems (tests that fail only because of this machine, not the change):
- kyubi-base `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`:
  the log refuses the storage it is given (`UnsafeStorage`, filesystem "ntfs" on Linux). Expected
  here; the storage check is unchanged.
- The first affected run ran without `USER` and duckdb, which this container lacks. Four tests
  failed for that alone: two in workspace_cli and one in kyubi-base settings ("cannot tell who is
  importing"), and one in parquet_export (duckdb). The run below sets both.

### Affected proof

`USER=builder`, `KYUBI_PARQUET_DUCKDB_PYTHON` set to a Python with duckdb, `KYUBI_SKIP_DOCKER_TESTS=1`,
and no `KYUBI_CONTRACT_LOAD`, so the run used the affected profile. The run took 729 s (975 s with
only the shipped backlog cut; 2,145 s at full sizes). It ran on the working tree (this pass's
changes) before this commit, so the head shows the parent.

```text
changed files: 10; touched crates: 2; affected: 20
== fmt: ok
== clippy: ok
== architecture: ok
error: 1 target failed:
    `-p kyubi-base --lib`
== tests: FAILED
AFFECTED RUN FAILED: base origin/main, 20 crates, head f07f9b67
```

The one failure is the expected storage refusal:
`run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`
(`UnsafeStorage { filesystem: "ntfs" }`; the storage check is unchanged). Every other affected test
passed, every contract copy included. The harness flagged 5 tests as running over 60 s, all
contract copies from the table: installed_sink_shared_contract (4 packages) and one
data_profiles_contract.

Reviewer's Windows run, 2026-11-21: the advanced clock hung on Windows
(unregistered_installed_package_delivery_contract ran ~3 h; on main the same test passes in
141 s). Cause: Windows runs installed packages' stdio on Tokio's blocking threads, and paused
time never advances while a blocking task runs, so a paused wait beside a live package pipe never
ends. Reviewer's fix: ContractClock::for_this_platform(): Windows uses the real clock, Linux and
macOS the advanced one; contract() uses it. Windows proof: that test 68 s, kyubi-sink-process and
sealed-link tests green, clippy clean. Next (for this lane): an advanced clock that does not
pause Tokio (virtual time offset for pacing, retry and restart budgets), so Windows is fast too.
