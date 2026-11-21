# SQL source (read from any database)
Status: BUILT, waiting for review (owner, via the reviewer, 2026-11-21: "we can't leave it
half-baked"; the reviewer: Ask, Site › In editing and a preview first, then BUILT; WANT.md 2a3a6a generic readers, In: SQL polling)

Branch: main-work/sql-source, from origin/main. Never push to main.

## Goal
One read-only reader over the existing SQL drivers (PostgreSQL, TimescaleDB, MySQL / MariaDB,
SQL Server). Products and systems are data (rule 13): tables or read-only queries, a change
column for "only what changes", poll interval, mapping into the model, credentials through the
secret store, the set-up screen and Ask.

## Build
| Step | What |
| --- | --- |
| 1 | `native-sql-in` on the shared plant-source layer; dialects and profiles as files |
| 2 | Read only: read-only session (checked), rolled-back transaction, every statement parsed and checked |
| 3 | Change column (watermark + key) as a position sealed in the log; exact resume inside a row |
| 4 | Foreign keys → each thing placed under what it belongs to (browse path and properties) |
| 5 | Set-up: with nothing written, reads built from the catalogue; table rows, relation, change column, newest value per signal; own SELECT; read every N s |
| 6 | Proof against a real PostgreSQL: relations, hostile SQL, load; tutorial 037 |

## What breaks (rule 14)
- Hostile SQL in a profile or own SELECT (second statement, DML, DDL, `SELECT INTO`, locks,
  sleep / file / network functions, a write hidden in a CTE): refused before it runs, with the reason.
- A forged position (SQL in a watermark or key): refused before anything runs.
- A login that could write: the session is read only and proven so (PostgreSQL, MySQL, MariaDB).
- A restart inside a row, or before a seal: nothing lost, doubled or reordered.
- A wrong password, a missing table, too many tables or rows: refused, the reason on the error tail.

## Result
| Piece | Where | Commit |
| --- | --- | --- |
| Reader, 5 dialects, Kepware narrow profile, statement check, positions, FK browse | crates/native-sql-in, connectors/native-sql-in | 4302826a |
| Plant-source: package-named positions, browse names, unsent batch dropped at stop for such packages | kyubi-plant-source | 4302826a |
| Reads built from the catalogue; own SELECT; read every N s; preview values | native-sql-in catalogue.rs | 21f0afc9 |
| Found points carry path and details; Choose points grouped by table with All / None, shared facts, newest value | engine-api FoundPoint, role-screen, web ConnectionStep | f3fc883e |
| Tutorial 037, this file | docs/tutorials/037-sql-source.md | bf32b101 |
| Set-up Ask: a package marks a field draftable; Kyubi drafts it from what browse found, never a secret; the SQL source's own SELECT | adapter-contract SetupField.draft; engine-api AskField; role-screen ask_drafts (shared with the schema Ask), front_door_field_ask; door /v1/set-up/ask/*; web AskLine | de973bb1 |
| Preview: a connection test keeps the newest readings it read (preview_readings = 5) | kyubi-base connections Preview; DraftTest.preview; web ConnectionStep | b8ccbc05 |
| Change a configured source from Site › In (SetupEdit::Open; signing replaces it) | engine-api, role-screen front_door_setup, web SiteParts and ConnectionStep | 708383eb |

| Test kind | Test |
| --- | --- |
| Unit | profile (dialects, SQL built, identifiers, literals), statement (hostile cases, 3 dialects), position, catalogue rules, payloads, times |
| Integration, real PostgreSQL 16 | tests/postgres.rs: FK path, watermark and exact resume, current values, built reads, own SELECT, every N s |
| Shared source suite (end to end to the log, replay, outage) | tests/conformance.rs `installed_shared_source_contract`, Kepware profile, live feed |
| Security | read-only session refuses INSERT / UPDATE / DROP / CREATE / nextval even as the owner; forged positions; hostile profiles and SELECTs; wrong password |
| Load | 100,030 rows (200,060 readings) in about 1 s; idle poll 8–15 ms; suite 680–935 sealed values/s against 500 declared |
| Integrity | restart inside a row: joined readings equal the first run exactly; replay suite (unsealed redelivered, sealed not again) |

| # | Decision (taken without asking; the safer option) |
| --- | --- |
| 1 | One package with the three wire families compiled in; a product is a dialect file, a system is a profile file. |
| 2 | Statements are checked with the `sqlparser` crate (Apache-2.0), plus the database's own read-only session; SQL Server has none, so its login must be read-only (said in the tutorial). |
| 3 | Position values are put into SQL as literals only after a strict check (number column: digits; text: no quote, backslash or control character); anything else is refused, never escaped. |
| 4 | Foreign keys travel on the existing browse path and properties, not a new contract type; the model review turns the path into relations. |
| 5 | A set-up value is one line, so the screen-built reads are JSON in the `reads` field; with none, the reads are built from the catalogue at connect by the stated rules. |
| 6 | A source's status code needs a quality table (the shared flag table), because the host refuses a status without a quality class. |
| 7 | At stop, a package that names its own position drops readings not yet offered: they are read again from the sealed position (the replay suite required it). |
| 8 | The card keeps six tags (the screens' limit); the description names every product for search. |

Proof (rule 16): `python3 tools/affected.py --base origin/main` at f3fc883e (89 crates; debug
info off, USER and the Python fixtures set): fmt and clippy ok; 405 `test result: ok`.

| Failure in the run | Verdict |
| --- | --- |
| kyubi-base `run_kokonoe::…acked` | known Windows-only test (fakes NTFS) |
| web design-system gate: Site tabs dark (2), first-run wizard small screens (2) | the same 4 fail on origin/main (check_web.py run there, 17 passing, 4 failing); not this lane |

Second run at 708383eb (after Ask, preview, Site › In change): 405 `test result: ok`, the same
kyubi-base Windows-only failure; web lint found a state set in an effect (fixed, f86936ed) and
the design-system gate showed a fifth failure, the rule Ask panel's Draft button measured in its
fade from disabled (the check now waits for animations to settle, 6051b2ed); then the same 4
failures as origin/main (17 passing). origin/main's own Cargo.lock is stale for `--locked`.

The real-PostgreSQL tests are `#[ignore]` (they need PostgreSQL installed) and were run
explicitly: `cargo test -p native-sql-in -- --include-ignored --test-threads 1`, 13 + 3 + 7 ok.

| # | Decision (second part) |
| --- | --- |
| 9 | Ask is generic: any package can mark a field draftable; the drafted value is only shown and the package's own check at the test is the gate (no checker copied into the engine). |
| 10 | The preview is the newest readings the test read (any source), not a separate query: one path, nothing collected. |
| 11 | A signing that applied marks every draft connection as configured: a later signing replaces them. Before, a second signing refused them as already configured (also when adding a source later). |

## Not covered (open)
- The preview shows the newest readings (values per signal), not whole rows.
- The real-engine test of opening a configured source covers the refusal (not configured) only;
  bringing one in is covered by the engine-api unit test and the web test, because a configured
  source lives in the workspace's committed collection, not in a file a test can write.
- MySQL, MariaDB and SQL Server were not run against real servers here; their dialects pass the
  unit checks only.
- The screen was not checked at 1280x720 in the cloud (the fake engine would not start here:
  "Error: Identity"); it is for the review on the laptop.
- Built reads are rebuilt from the catalogue at each connect: a schema change can change a
  table's change column; write a profile to pin it.
