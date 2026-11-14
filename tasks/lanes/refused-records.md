# Refused records and safe database values
Status: BRIEF

Branch: main-work/refused-records, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/refused-records.md and build it.`

## Brief
Goal: a destination that refuses one record for good no longer blocks delivery forever, and
no value can change the meaning of a database statement (store and forward, WANT 2a3).
Covers: the shared destination host and the generic SQL destination. Does not cover: log
trimming, the Kafka position fault, sources, any per-vendor code.
Build on: crates/kyubi-sink-process (the retry loop near lib.rs:633-699, the size refusal near
:598), its conformance.rs contract, crates/kyubi-sql-sink (layout.rs sql_values,
context_layout.rs), the health records and status observer that already exist.

Change, part 1 (owner decision 2026-11-14: set aside, alarm, stop after a limit):
1. The destination contract tells "try again" from "never accepted" (a package says which; the
   host knows no protocol). Unknown counts as "try again".
2. A record never accepted is written to a set-aside store beside the position, sealed as a
   health record once, shown by `status` with count and first cause; delivery continues.
3. After a per-destination limit of refusals in a row (a setting; 1 means stop on the first)
   the destination stops, raises one alarm and waits for a person. Nothing is deleted.
4. A command resends the set-aside records after the cause is fixed.
Change, part 2:
5. Values reach the database as bound parameters wherever the driver allows; where a profile
   cannot bind, one escaping function per dialect, declared in the profile, and a profile that
   lacks what it needs (for example MySQL without NO_BACKSLASH_ESCAPES) is refused at load.
6. CSV output guards values a spreadsheet would run as a formula.

What breaks (each needs a test in the shared contract, run unchanged by every package):
- load: 10,000 records with every 100th refused: the rest arrive in order, counts match.
- far side: refuses everything: stops at the limit, one alarm, position does not move.
- far side down (not refusing): retries forever as today; nothing is set aside.
- kill between "set aside" and "position moved": after restart no record is lost or set aside twice.
- hostile values: `'`, `\`, `;--`, a NUL, 1 MB of text, a newline, `=cmd|...`: stored exactly
  as sent or refused; never run. Against the loopback simulator of each SQL profile.
- a month of running: the set-aside store has a size limit (a setting); when full, stop and alarm.
Settings, not code: the limit, the store size, the escaping rule per dialect.
Don't: change the log format, skip a record silently, add per-vendor branches in shared code.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings; cargo test for
the crates touched. Say exactly which tests you could not run and why.

## Result
(builder: commit per part; per "What breaks" line, what happens and the test that proves it;
"assumed" is not accepted.)
