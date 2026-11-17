# The destination host finishes its job list
Status: BUILT

Branch: main-work/destination-host. It starts from main-work/refused-records with
main-work/source-safety merged in (text merge only, not yet compiled: make it build first and
say what you had to change). One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/destination-host.md and build it.`

## Brief
Goal: store and forward holds on a bad day for every destination, with the shared jobs done
once in the host and none in a package (WANT 2a3; ADR 0041).
Covers: crates/kyubi-sink-process, the destination side of kyubi-bin's run, the position
store. Does not cover: log trimming, sending many records per round trip inside a package,
Kafka's missing resend key, sources.
Build on: the set-aside store and stop marker from refused-records (reuse its "stopped, waits
for a person" state and its alarm; do not add a second), kyubi-core/src/retry.rs from
source-safety (the one shared wait-and-retry piece), FilePositions, the status observer.

Change:
1. Bookmark you can trust. A missing bookmark means a new destination: it starts where a
   setting says (the beginning, or now). A bookmark that exists but cannot be read, is
   damaged, is for another log, or is ahead of the log is never treated as "start again":
   the destination stops with a plain cause and waits for a person, who chooses with a
   command. A failed read of the log's head is an error to retry, never "empty".
2. Slow destination. A batch that runs out of time is tried again smaller (down to one
   record) and grows back after successes; sizes come from settings. One record that still
   cannot finish in time after a stated number of tries: stop and alarm. It was not refused,
   so it is not set aside.
3. Waiting and pacing. Failures wait through the shared retry piece (growing, with spread, to
   a ceiling). After a stated number of failures in a row the destination is "down": no child
   is started for each try, one light probe per wait. After it returns, catch-up is paced by a
   ceiling of records per second (a setting) and live data is not starved by old data.
4. A destination that ends is started again. Any way a destination's task can end (error,
   panic, incompatible package) leads to a restart through the same waits, a limit per hour,
   then stop and alarm. `status` shows state, cause and next try. Package error output is
   kept (bounded) and shown with the cause, not thrown away.

What breaks (each a test in the shared contract, run unchanged by every package):
- load: 100,000 records behind an outage: all arrive once, in order, at or under the pace.
- far side slow: each record takes just under the time limit: batches shrink, progress never
  stops, nothing is resent.
- far side down for 500 tries: waits reach the ceiling, child starts stay bounded, one
  outage record, one recovery record.
- three destinations return at the same moment: their first tries are spread, not together.
- bookmark file: truncated, random bytes, 1 MB, for another log, ahead of the log, unreadable:
  stop and wait, never a resend from the beginning; kill during save: the old or the new, never
  a broken one.
- destination task panics at every start: restarts stop at the limit, one alarm, the other
  destinations unaffected.
- hostile: a package answers with a huge or malformed reply, or 10 MB of error output.
- a month of running: no counter, buffer, kept output or state file grows without a limit.
Settings, not code: start point, batch sizes, tries, waits, pace, restart limit, kept output.
Don't: change the log or its format, add retry code outside the shared piece, add protocol
knowledge to the host, weaken "position moves only after exact confirmation".
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings; cargo test for
the crates touched, with KYUBI_TEST_PLUGIN_PYTHON set. Say exactly what you could not run.

## Added 2026-11-16 (reviewer): catch up, then finish
Main has moved a long way since this branch was made (refused records, order after a restart,
safe reading of machines, the scans, the timing fixes are all merged). Do this, in order:
1. `git merge origin/main`. The two branches this one started from are now merged on main in
   their final form: where they conflict, take main's version of their code and keep only
   this branch's own four parts.
2. Make it build, then run `cargo test --workspace` (name every test your storage refuses)
   and `tools/smoke/run.py` for the cases that need no Docker.
3. Fill in Result per "What breaks" line and set Status: BUILT. Push.

## Result
Commits: part 1 `1f76355d` bookmark, part 2 `7b15eee3` slow destination, part 3 `1b47f586`
waits/down/pace, part 4 `3cbdab03` restarts and status, tutorial `e12a7be6`
(docs/tutorials/destination-host.md). Catch-up (2026-11-16): `ce3c9e3d` merges origin/main,
`ab976b55`, `d6e7c00f`, `c585e39a` make it build and pass.

Merge: no textual conflicts. Checked that the merge equals main plus this branch's own parts:
this branch's diff (`f3f497ec..e12a7be6`) applied on origin/main gives a tree identical to the
merge (only this file differs), so main's versions of refused-records and source-safety stand.
What I had to change after the merge:
- Build: main added an exhaustive front-door serializer for a destination's status; part 4
  added `state` and `next_try`. They are now sent as `state` and `next_try_ms`, the keys
  `status --json` already uses (crates/kyubi-front-door/src/wire.rs).
- Test package carried the credential canary in its own file (part 4's "dies" mode), so the
  shared contract's privacy check failed on the installed copy. The package now echoes the
  credential it was given; the hostile test also asserts the cause shows `[redacted]`, so it
  proves the host removes the real value (testdata/sink_fixture.py, tests/installed.rs).
- load did not finish in 1,200 s for Kafka, MQTT JSON and Sparkplug. Measured cause: each turn
  starts a replay at the bookmark. The log's index has one entry per 4,096 frames, so every
  two-record turn (these test packages run at batches of 2) rescanned up to ~1 MB, about
  20 ms a turn. The contract's test logs now use `index_stride(16)`, a log setting, not a format
  change. Load now runs in about 3 min for the slowest package. At a shipped batch of 256
  this rescan costs about 2 KB a record. A destination shrunk to batches of one is limited by
  its far side, not by this.
- Added checks the brief asked for that no test made: `slow` now asserts batches grow back
  after confirmed batches. `destination_state_cause_and_next_try_survive_the_status_cache`
  (kyubi-bin) checks that status keeps state, cause and next try, and that an older status
  without them still reads.

Per "What breaks" line (all in `conformance::contract`, which every destination package's
conformance test calls unchanged; names are functions in
crates/kyubi-sink-process/src/conformance.rs):
- load: `load`. 100,000 records sealed while the far side is down for 10 tries. After it
  returns, every record arrives once and in order (confirmed == 1..=100000), and the time
  taken is at least what the records-per-second ceiling allows.
- far side slow: `slow`. Each record takes 3/5 of the deadline. Batches shrink to one, grow
  back after confirmed batches, every record arrives once (nothing resent), no alarm, no stop.
  One record that never finishes stops after `slow_tries` with one alarm, position unmoved and
  nothing set aside.
- far side down for 500 tries: `outage`. 500 tries are 500 opens (one child each, nothing
  else) with 500 waits, all at or under ceiling plus spread, reaching the ceiling. One outage
  record, one recovery record, and the 20 records arrive in order after recovery.
- three destinations at the same moment: `together`. The three first waits are not all equal
  (spread), and each is at most 400 ms.
- bookmark file: `bookmarks`. Truncated, random bytes, 1 MB, another log's, ahead of the log,
  and unreadable (a folder in its place) each stop with a cause naming the bookmark, one
  alarm, nothing resent. Continuing from where the person chose sends only 5 and 6. A missing
  bookmark with `start = now` begins after the head. A head that cannot be read is retried
  (no stop, nothing sent), then delivery reaches 6. Kill during save: a partial temporary file
  beside the bookmark still reads as the old one, and a reader racing 300 saves only ever sees
  old or new, never broken or backwards.
- destination task panics at every start: `restarts`. With `restarts_per_hour = 3` it stops
  with one alarm. The cause names "restarted 3 times" and the panic, and the state is
  stopped. A second destination run beside it delivers every record and ends cleanly.
- hostile: `hostile_package_replies_and_error_output_stay_bounded`
  (crates/kyubi-sink-process/tests/installed.rs). A 32 MB reply and a malformed reply each
  fail delivery within the deadline. 10 MB of error output does not block the child and the
  record is confirmed. A package that exits shows its last words with the cause, bounded to
  the kept size, with the credential redacted. This one runs against the test package only:
  a real package cannot be made to misbehave without changing it.
- a month of running: `month`. 50,000 failures (more than a month of tries at the ceiling)
  keep every wait under the ceiling. Failure and success counters saturate at u32::MAX
  without wrapping or panicking, and batch size never exceeds the package's. A 10 MB cause is
  kept at `kept_output_bytes`. 500 saves leave one bookmark file under 4 KB.

Checks run (Linux container, not the Windows laptop; CARGO_INCREMENTAL=0,
KYUBI_SKIP_DOCKER_TESTS=1, KYUBI_TEST_PLUGIN_PYTHON=python3):
- `cargo fmt --all --check`: clean. `cargo clippy -D warnings --all-targets` on kyubi-sink-process,
  kyubi-bin, kyubi-front-door, kyubi-core, kyubi-process, kyubi-config, kyubi-wal,
  kyubi-sql-sink, kyubi-tui: clean.
- `cargo test --workspace --no-fail-fast`: 282 test binaries, 1883 passed, 37 ignored (the
  repository's own `#[ignore]`s; none run), 5 failed. All 5 failed because storage refused
  them ("No space left on device", os error 28; the container's disk allowance was full):
  - kyubi-mqtt `installed_sparkplug_delivery_contract`
  - native-mysql `replay_and_lost_confirmation_keep_exact_remote_rows`, `data_profiles_contract`
  - native-postgres `replay_and_lost_confirmation_keep_exact_remote_rows`,
    `installed_sink_shared_contract`

  After freeing space, rerun on their own they pass: kyubi-mqtt `--test installed` 10/10,
  native-mysql `--test conformance` 11/11, native-postgres `--test conformance` 11/11. Also
  rerun after the last edits: kyubi-sink-process `--test installed` 4/4 and the new kyubi-bin
  status test.
- Environment, not code, in the first run: two tests need an operating-system user name, which
  the container lacks (`settings::tests::loading_refuses_a_readiness_deadline_below_a_connection_exchange`,
  `workspace_cli::ingress_component_file_uses_shared_review_reopen_and_stale_protection`), and
  `parquet_export::exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file` needs
  KYUBI_PARQUET_DUCKDB_PYTHON. With USER set and a duckdb Python they pass. The counts above
  are from that run.
- `tools/smoke/run.py`: 74 PASS, 0 FAIL among the cases that ran. opcua passes short and deep
  with asyncua installed. Not run:
  - 22 Docker cases (influxdb-server, kafka, mariadb-server, mqtt-json, mqtt-sparkplug,
    mqtt-own-names, mysql-server, postgres-server, sqlserver-server, telegraf-in-server,
    timescaledb-server; short and deep each).
  - native-openmaint-real needs a real openMAINT server and session.
  - plc4x-modbus (a source, outside this lane): with the jar built it fails on Linux because
    tests/smoke_server.py rebinds its port without SO_REUSEADDR ("Address already in use" on
    the resumed simulator). Not changed here.
- Not run: the tutorial, step by step after the merge.

### REDO fixes (2026-11-16, Linux container, not the Windows laptop)
Commits: `754d896b` merge main, `5a672c3b` load at the shipped batch, `d18ae470` tutorial,
`003348db` revision test, `3a630411` disk work off the async workers, `bac29f58` its contract test.

Fix 1, load on Windows. Measured on Linux (I have no Windows machine; a turn's parts are named so
the laptop can compare). MQTT JSON, load at batches of 2 (50,000 turns, 437 s of turn time):
per turn 1.3 ms replay start, 6.6 ms package round trip, 0.9 ms bookmark save, pace 0. All three
are per batch, so this was the test, not the product: at the package's shipped batch of 256 the
same 100,000 records take 391 turns (per turn 19 ms replay, 48 ms round trip, 1.1 ms save) and the
whole case finishes in 35 s. The Windows run (about 30 ms a turn, 1,500 s) is the same 50,000
turns with a slower save and pipe, so at the shipped batch it is about 391 turns.
- `load` now runs twice: at the package's shipped batch (100,000 records, limit 1,200 s, not
  raised) and at the fixture's own small batch (4,000 records, limit 300 s). Both are data in
  crates/kyubi-sink-process/src/conformance-load.toml, not code.
- A fixture gives its shipped-size copy through a new `Fixture::shipped()` (default: itself).
  MQTT JSON and Sparkplug, Kafka and the test package return a copy at the batch in their own
  delivery declaration; the SQL, InfluxDB and webhook fixtures already run at it.
- Linux times: shipped 34.7 s, small 18.5 s (before fix 3); 29.8 s and 17.7 s after it.

Fix 2, merge main. Three conflicts resolved as the Review said: adapter_sink.rs keeps main's
`select_revision` and this branch's `load` doc; position.rs has `read`/`set` and
`select_revision` in `impl PositionStore for FilePositions`, resetting with
`self.set(destination, log, None)` before the revision file; lib.rs calls `select_revision`
before `bind` when the package has a revision. One change beyond that, so part 1 still holds: a
destination with no bookmark and no revision file only records the revision; it does not write a
"beginning" bookmark, so its `start` setting decides (otherwise every context package would start
at the beginning even with `start = "now"`). A bookmark from before revisions, or a changed
revision, still replays from the beginning. Test:
`position::tests::a_new_revision_replays_but_a_new_destination_keeps_its_start_setting`.

Fix 3, disk work off the async workers. Every bookmark read and save, revision choice, set-aside
put, stop marker and the stopped-destination poll inside `turn`/`run` (and the supervisor's stop)
now runs through one helper, `refusal::on_disk`, on Tokio's blocking pool. The order is unchanged:
a batch is confirmed, then saved, and the position moves only after the save is on disk. A save is
held by the destination until it lands. If a turn is cut off (its outer timeout) during the save,
the next turn or bind finishes that save first, so saves never land out of order or backwards.
The bookmark format is unchanged.
- Test: `slow_disk` in the shared contract (run by every package). A store takes 2 s per save. The
  worker keeps running other work during the save (at least 20 ticks of 5 ms counted while saving),
  a turn cut off mid-save leaves the position unmoved, and the next turn finishes the save and sends
  1..=4 once and in order. Against the code before fix 3 it fails ("the save outlasts the cut").
- Turn time measured on Linux only, whole load cases before and after: shipped batch 34.7 s to
  29.8 s, small batch 18.5 s to 17.7 s. Not measured on Windows: no Windows machine here.

Checks run (CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2, KYUBI_SKIP_DOCKER_TESTS=1,
KYUBI_TEST_PLUGIN_PYTHON=/usr/bin/python3, USER=root; debug info off, CARGO_PROFILE_*_DEBUG=0,
because the full workspace with debug info does not fit this container's disk):
- `cargo fmt --all --check` clean; clippy `-D warnings --all-targets --all-features` on
  kyubi-sink-process, kyubi-mqtt, kyubi-kafka, kyubi-core clean.
- `cargo test --workspace --no-fail-fast`: 283 test binaries, 1,913 passed, 1 failed, 37
  ignored. The failure is `parquet_export::exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file`:
  "set KYUBI_PARQUET_DUCKDB_PYTHON to Python with duckdb installed". With duckdb installed and
  that variable set it passes on its own. No test was refused for lack of disk in this run.
- `tools/smoke/run.py`: 74 PASS, 0 FAIL. Skipped: 22 Docker cases and native-openmaint-real
  short and deep (need a real openMAINT server). Stress cases: template-store-forward PASS (after
  fetching the pinned Toxiproxy 2.13.0 into .build-tools, SHA-256 checked); plant-store-forward-server
  and plant-position-regression skipped (Docker). plant-store-forward FAILS twice the same way:
  "Source test exceeded readiness deadline; previous revision retained". origin/main (`4d5cdde4`)
  fails the same way in the same container, so it was failing before this branch. It is in the source
  test path (kyubi-bin connections.rs), which this lane does not touch. Not fixed here.
- Not run: the tutorial step by step; any Windows measurement.

## Review (2026-11-16, on the Windows laptop)
Verdict: REDO, two things.
What holds: joined with main the four parts build; fmt and workspace clippy pass;
`cargo test --workspace` 1,911 pass, 2 fail, 35 ignored.
1. The `load` scenario does not finish on Windows. kyubi-mqtt tests/installed.rs
   `installed_json_delivery_contract` and `installed_sparkplug_delivery_contract` fail with
   "not done within 1200s" (conformance.rs `load`, the second run_until), in the full run,
   alone on the joined tree (1,496 s) and alone on this branch at 46dd718 (1,500 s), so it
   is this branch, not load on the machine and not the join. Less than 83 records a second
   for 100,000 records. Measure where a turn's time goes on Windows (replay start, bookmark
   save and its directory sync, the package round trip) and say it in Result. If the cost is
   per batch and the MQTT test package runs at batches of 2, that is the test, not the
   product: run `load` at the package's shipped batch size and keep a separate small-batch
   case with a time limit that is data. If the cost is in the product, fix it there. Do not
   raise the 1,200 s limit.
2. Main moved again (the generic context shape). `git merge origin/main` gives three
   conflicts; this join builds and passes everything else, so do it the same way:
   - crates/kyubi-core/src/adapter_sink.rs: keep main's `select_revision` trait method and
     your doc comment for `load`.
   - crates/kyubi-sink-process/src/position.rs: take your `impl FilePositions { fn read ...
     fn set ... }`, and put main's `select_revision` into your `impl PositionStore for
     FilePositions`, resetting with `self.set(destination, log, None)?` ("at the beginning",
     on purpose: a reviewed layout change replays), before writing the revision file.
   - crates/kyubi-sink-process/src/lib.rs: before your `self.bind(log)?;` call
     `select_revision` when `self.factory.revision()` is Some, as main did.
Then `cargo test --workspace` and the no-Docker smoke; fill in Result; set Status: BUILT.

## Added 2026-11-16 13:20 (reviewer, from the Rust guidelines audit)
3. Disk work blocks the async delivery workers: the bookmark save and its directory sync,
   the set-aside store and the `parked` polling do std::fs inside `ProcessSink::turn`/`run`
   (kyubi-sink-process src/lib.rs, position.rs, refusal.rs). Move that file work off the async
   workers (spawn_blocking, or one owned writer task per destination), keeping the order
   "confirmed, then bookmark saved" exactly as it is. Measure a turn on Windows before and
   after and put both numbers in Result. No change to the bookmark format.
Then: cargo test --workspace and the no-Docker smoke; update Result for fixes 1 to 3; set
Status: BUILT on line 2; push.
