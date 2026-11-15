# Refused records and safe database values
Status: REDO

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
Part 1 (set aside, alarm, stop after a limit, resend):
- Contract: `Outcome::Refused { at, reason }` (records before `at` confirmed, `at` never accepted;
  session stays open). `Error::Refused`/`Error::Answered`; anything else stays "try again".
  The host's own size refusal (record larger than the request budget) uses the same path.
- Store: `SetAsideStore` (core) implemented by `FilePositions` beside the position (same hashed
  name, `.aside/`): one sealed file per record (label, seq, cause, envelope, SHA-256), written
  once by sequence; size limit; durable stop marker. `kyubi status` reads it (count, first cause,
  STOPPED). `kyubi kokonoe resend <destination>` resends, removes confirmed ones, lifts the stop.
- Settings: `config/set-aside.toml` (refusals in a row, store bytes), replaced per site/destination
  by `kokonoe/set-aside.toml`. One `DeliveryStopped` alarm (critical) into the run's alarm hand-off.
- SQL: drivers keep the server's code (`answered`); `refused_codes` in each profile (with its
  public page) decides "never accepted"; rows before it commit, the batch reports the refusal.
What breaks, part 1 (all in `conformance::refusals`, called from the shared `contract`, run
unchanged by template-sink, postgres, mysql, sqlserver, webhook, influxdb, kafka, mqtt json and
sparkplug and the installed fixture; all pass here on Linux):
- load 10,000 / every 100th refused: 9,900 arrive once in order, 100 set aside, position 10,000.
- refuses everything (limit 3): 2 set aside, third stops, one alarm, position stays 2 across
  more turns and a restart; limit 1: nothing set aside, position None, one alarm. Resend → continues.
- far side down: three failed turns, nothing set aside, no stop/alarm, then delivers to the head.
- kill between set aside and position: `CrashOnce` store loses the save; after restart position 10,
  record 5 set aside once, 1-4 and 6-10 arrive.
- month of running: store sized for two records; third → "set-aside store is full" stop, one alarm.
- Also: tests/server.rs (refusal keeps the session open, cause redacted), position.rs unit test
  (sealed once, seal break detected, limit, summaries), sql-sink `a_row_never_accepted...`,
  profile `refused_codes...`, kyubi-config `shipped_and_site_set_aside_settings_load`.
- Not changed: the MQTT test fixture now gives each log its own state folder, as the host does.
  Sparkplug refuses to close a session that never published; the refusal scenarios ignore
  close results only where nothing reached the package.
Part 2 (safe database values, CSV):
- Every SQL profile has `[values]`: `bound` with its placeholder (`$`, `?`, `@P`), or, only for
  a transport that cannot bind, `escaped` with one named function and `requires` words that a
  `prepare` statement must contain; missing/unknown choice refused at load (`SqlPlan::validate`).
  The generic `Planned` renders identifiers from layout data and every value (row keys, layout
  columns, context rows, readbacks) through one `Binder`. PostgreSQL binds in the server's types
  (binary NUMERIC for u64, TIMESTAMP); MySQL/MariaDB prepared statements and SQL Server RPC
  send exact text the server converts. Shipped profiles: all five `bound`.
- Loopback simulators now speak PostgreSQL extended query, MySQL prepared statements and TDS
  parameter RPC; they record statement text and values apart while `trace.on` exists.
- CSV: `kyubi-mapping-csv` `guard`/`unguard` on mapping and naming-rule export/import.
What breaks, part 2:
- hostile values: `qualification::hostile` (8 values incl. NUL, 1 MB, newline, `=cmd|`, DROP
  TABLE) runs for postgres, mysql, sqlserver and, via `profiles(.., "hostile")`, TimescaleDB and
  MariaDB: each stored exactly (sealed evidence equals receipt, value arrived as a parameter) or
  set aside; no traced statement text holds a quote or any value. All pass.
- escaping without NO_BACKSLASH_ESCAPES refused: profile test `escaping_profile_lacking_...`.
- PostgreSQL binary encodings: native-postgres `bound_values_take_the_server_type_exactly`.
- CSV: mapping-csv `cells_a_spreadsheet_would_run_are_kept_as_text_and_read_back_exactly`.
Check (Linux, this container): cargo fmt --check pass; clippy -D warnings pass on kyubi-core,
kyubi-sink-process, kyubi-sql-sink, kyubi-config, kyubi-bin, kyubi-mqtt, kyubi-mapping-csv,
native-postgres/mysql/sqlserver/webhook; cargo test pass for those plus template-sink,
native-influxdb, kyubi-kafka. Not run: Docker real-server tests (KYUBI_SKIP_DOCKER_TESTS=1; no
Docker here), so bound parameters against real PostgreSQL/MySQL/MariaDB/SQL Server/TimescaleDB
servers are unproven; smoke run (needs Docker for SQL cases); Windows. kyubi-bin
`workspace_cli::ingress_component_file_uses_shared_review_reopen_and_stale_protection` fails
here with and without this lane ("cannot tell who is importing": no user name in this container).
Tutorial: docs/tutorials/refused-records.md.

## Review (2026-11-15, on the laptop, joined with main 69ee4b3)
Verdict: REDO, small. The branch merges onto main without conflict; fmt and workspace
clippy -D warnings pass; `cargo test --workspace` here: 1,857 pass, 3 fail, 6 ignored. The
refusal scenarios, the set-aside store and the bound values all pass on real storage,
including the SQL, Kafka, MQTT and webhook packages. Not yet run by me: the smoke set and
the real database servers; I run those after these fixes.
Fixes:
1. Three tests fail on the joined tree and pass on main (69ee4b3):
   - kyubi-config tests/setup.rs `candidates_survive_checkout_line_endings_without_
     accepting_metadata_changes`: setup.rs:39, `Invalid("descriptor schema is invalid")`.
   - kyubi-gateway tests/configuration_input.rs `describe_pins_a_verified_workspace_and_
     exposes_its_captured_driver_policy` (line 154, `before.status.success()`) and
     `describe_consumes_reviewed_byte_budget_and_preserves_digest_after_reopen` (line 46,
     "invalid configuration syntax or schema at line 14, column 1").
   Main moved under you (old file formats are refused now; two front-door crates exist).
   Merge origin/main, find which of your files these tests now read as a descriptor or a
   configuration (suspect: the new config/set-aside.toml, or a `[values]` table in a
   profile), and fix it where it is. Do not loosen either test.
2. Run `cargo test --workspace` before BUILT, not only the crates you touched; name every
   test your storage refuses. Run `tools/smoke/run.py` for the cases that need no Docker.
   The smoke case native-dnp3 is a known open fault on main (a slow live read): report it,
   do not fix it here.
3. Say in Result what a person sees in `kyubi status` for a stopped destination, word for
   word, and add that to the tutorial if it is not there.
