# The destination host finishes its job list
Status: BRIEF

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
(builder: commit per part; per "What breaks" line, what happens and the test that proves it;
"assumed" is not accepted.)
