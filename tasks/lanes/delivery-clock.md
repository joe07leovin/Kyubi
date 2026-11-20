# Delivery contract on a test clock
Status: STUCK (owner 2026-11-20: "we are testing from yesterday night")
Stuck on: "under 60 s per copy" (see Result, Owner decision). Everything else in Done when passes.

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

Check output:
- Real-time run (`real_time_delivery_contract --ignored`, nightly chaos workflow only): pass, 74.9 s.
- 20 runs in a row of `unregistered_installed_package_delivery_contract`: 20/20 pass, 41.9 to 46.9 s.
- The kit's clock unit tests pass (overlapping waits and cancellation; blocking bookmark save).
- Affected run: see "Affected proof" below.

Per-copy times on the test clock (clean run, final code), with the real-clock time where measured:

| Copy | Test clock | Real clock | Where the time goes (test clock) |
| --- | ---: | ---: | --- |
| kyubi-sink-process unregistered_installed_package_delivery_contract | 35.9 s | 74.9 s | load 20 s, refusals 15 s |
| kyubi-sql-sink site_keys_load_replay_and_trigger_refusal_use_shared_delivery | 39.9 s | - | 10,000 rows through the SQL fixture |
| sealed-link installed_link_passes_the_shared_destination_contract | 72.7 s | 108.3 s | load 41 s |
| template-sink copied_sink_passes_unchanged_delivery_suite | 101.8 s | - | load 77 s, refusals 9 s |
| kyubi-mqtt installed_sparkplug_delivery_contract | 119.9 s | - | load 49 s, refusals 45 s |
| kyubi-mqtt installed_json_delivery_contract | 122.0 s | - | load 53 s, refusals 46 s |
| kyubi-mqtt installed_sparkplug_contracts_pass_with_templates_on | 122.8 s | - | same suite again with templates |
| kyubi-kafka installed_kafka_delivery_contract | 124.9 s | 157.1 s | refusals 52 s, load 44 s |
| native-mysql installed_sink_shared_contract | 210.5 s | - | load 159 s, refusals 21 s |
| native-mysql data_profiles_contract | 245.3 s | - | load 209 s, refusals 25 s |
| native-webhook installed_sink_shared_contract | 292.7 s | - | load 244 s, refusals 28 s |
| native-postgres installed_sink_shared_contract | 318.9 s | - | load 276 s, refusals 30 s |
| native-postgres data_profiles_contract | 331.4 s | - | as above, per data profile |
| native-sqlserver installed_sink_shared_contract | 334.9 s | - | load and refusals, as postgres |
| native-influxdb installed_sink_shared_contract | 376.4 s | - | load 299 s, refusals 34 s |
| native-webhook data_profiles_contract | 0.0 s | - | no matching webhook profile |

Waiting is now nearly gone. On the test clock outage takes 0.2 s (real 13.5 s), slow 1.7 s (15-19 s)
and adaptive 1-10 s. What is left is real delivery at the kept sizes: `load` sends 100,000 records
at the shipped batch plus 4,000 at the small batch, and `refusals` sends 10,000. Each record goes
through the installed package to its simulator. Sampled stacks show the package waiting on one
round trip per row to the Python simulator, with the debug-built package near 60% of a core and the
simulator near 30%. Kafka's load takes 43 s on the test clock and 42 s on the real clock: it is
throughput, not waiting.

Owner decision: 13 of the 15 copies with a contract stay over 60 s. Only the kit's own copy and the
SQL site-key copy are under it. This lane cannot fix that without breaking its own rules. The choices are:
(a) a smaller load backlog for the affected run, with the full 100,000 nightly; this changes
conformance-load.toml sizes, which the Brief forbids without you;
(b) faster packages or simulators (batched statements, a release-built package for tests), outside
this lane;
(c) accept these times.

Tests over 10 s: every copy above except the empty webhook profile run, all for the reason in its
row. In the same suites, the mqtt tests listed by the first pass (11-12 s each) are real broker
sessions and replays, not waits. The affected run below names every test that ran over 60 s.

Load and security (rules 14): sizes are unchanged (load 100,000 + 4,000, refusals 10,000, outage 500
tries, 50,000-wait month). Each case still asserts what the destination received (once, in order,
nothing resent, set-aside counts, one alarm). Real far sides keep real I/O. The two clock-exposed
faults above were fixture timing faults, not host faults. Both fixes keep every check. There is no
new user path, so there is nothing to try (no tutorial).

Problems (tests that fail only because of this machine, not the change):
- kyubi-base `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`:
  the log refuses the storage it is given (`UnsafeStorage`, filesystem "ntfs" on Linux). Expected
  here; the storage check is unchanged.
- The first affected run ran without `USER` and duckdb, which this container lacks. Four tests
  failed for that alone: two in workspace_cli and one in kyubi-base settings ("cannot tell who is
  importing"), and one in parquet_export (duckdb). The run below sets both.

### Affected proof

`USER=builder`, `KYUBI_PARQUET_DUCKDB_PYTHON` set to a Python with duckdb, `KYUBI_SKIP_DOCKER_TESTS=1`.
The run took 2,145 s. It ran on the working tree (the changes below) before this commit, so the head
shows the parent.

```text
changed files: 9; touched crates: 2; affected: 20
== fmt: ok
== clippy: ok
== architecture: ok
error: 1 target failed:
    `-p kyubi-base --lib`
== tests: FAILED
AFFECTED RUN FAILED: base origin/main, 20 crates, head 5e2ba07
```

The one failure is the expected storage refusal:
`run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`
(`UnsafeStorage { filesystem: "ntfs" }`). Every other affected test passed, every contract copy
included. Tests the harness flagged as running over 60 s, each a contract copy from the table:
installed_kafka_delivery_contract, installed_json_delivery_contract,
installed_sparkplug_delivery_contract, installed_sparkplug_contracts_pass_with_templates_on,
installed_sink_shared_contract (influxdb, mysql, postgres, sqlserver, webhook),
data_profiles_contract (mysql, postgres), installed_link_passes_the_shared_destination_contract,
copied_sink_passes_unchanged_delivery_suite.
