# 024 — Context arrives in the database as tables
Status: BUILT

First: start this only when 023 (sealed-through) is BUILT, committed and pushed. 023 need not
be reviewed yet; if its review comes back REDO, finish that before continuing here.

## Brief
Goal: WANT 2a3a4a, whole item (moved up by the owner, 2026-11-13: "what is the use of having
an ontology and a flat table?"). Every way out that can hold tables or documents receives the
confirmed context beside the readings, so "all temperatures on line 2" is one plain query in
the customer's own database.
Change:
1. One neutral shape, in shared code, no vendor or level name in it: assets (each with its
   kind), parts (which asset belongs to which), points (which signal belongs to which asset,
   with measure, unit and sort). Each row carries the version of the context it came from
   (the approved mapping's version today; a context edition id when 2a3a4 exists: leave the
   slot) and from when it holds. Built from what is already confirmed in the mapping, the
   schema pack and the dictionary through ContextResolver. Unsure is left empty, never guessed.
2. A change is a new row; the old row is closed with its end time, never overwritten, so a
   past reading is still explained by the context of its day. The same context delivered
   twice changes nothing.
3. Readings join to points by point. The sink contract (sink-v1) gains context delivery as
   something a package declares it can take, announced through the version labels so an
   older package still runs; the host sends context through the same sealed, positioned,
   acknowledged path as readings. No second delivery path.
4. SQL destinations (PostgreSQL, TimescaleDB, MySQL, MariaDB, SQL Server) get three tables
   through the one shared sink. Table and column names are layout data, with the mechanism
   merged on 2026-11-13 (`crates/kyubi-sql-sink/layouts`); the shipped layout is new, a
   renamed one must work, a layout that drops the link from points to assets is refused.
5. The webhook and InfluxDB get the same rows in their own form from the same layout file.
   Broker ways out (MQTT JSON, Sparkplug, Kafka) carry it as one retained or keyed context
   message per asset, names from the publication layout of task 022.
6. The shared sink suite gains: confirmed context arrives; unsure does not; a changed mapping
   closes one row and opens one; replay after a crash adds nothing; the join returns the
   expected rows; a destination that does not declare context is left alone.
Reuse (rules.md 11, 13): kyubi-sql-sink and its layouts, ContextResolver, the version labels,
the sink suite. No per-database copy.
Don't: batches (2a3a4a2, next task); context editions and the lock (2a3a4); a screen; any
table or column name in Rust outside tests.
Check (build with Docker stopped; then one real database per foreground call,
`run.py --no-build --case <id>`, never several in the background on this laptop):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on touched crates;
  `cargo test` for touched crates; the adapter-agnostic guard.
- smoke: every SQL destination's loopback and real-server case PASS, plus webhook and MQTT.
- Tutorial docs/tutorials/024-context-in-your-database.md (rules.md 12): against the
  PostgreSQL simulator and the real server, run the join "all temperatures on one line" and
  show the rows; rename one column in the layout and run it again; remap one point and show
  the closed and the new row.

## Result
Commit: task-024-context-tables (this commit).
Changed: resolver-backed confirmed assets/parts/points, canonical point identities, version/edition slots and effective intervals; guesses remain absent; only changed/removed meanings close, replay adds nothing.
Sealing/contract: one new canonical sealed context record, captured from the exact approved immutable bundle; optional versioned sink capability on the existing positioned/acknowledged path; legacy sinks keep their original records.
Destinations: shared layout-owned SQL tables and webhook/Influx documents; retained/keyed per-asset MQTT JSON/Sparkplug/Kafka context; shared publication layout; new opt-in context layouts preserve existing layouts and data.
Checks: fmt PASS; affected-crate all-target Clippy -D warnings PASS; core/context/sink/SQL/native destination/MQTT/Kafka suites PASS; 13 focused runtime reload tests and adapter-agnostic guard PASS; no new dependencies.
Proof: confirmed/guessed fields, ownership refusal, changed/removed history, crash replay, late source-time joins, old sink isolation, original payload goldens, retained selection/rebirth and Kafka independent mock-broker readback PASS; Influx/webhook independent protocol readback PASS.
Smoke: PostgreSQL/TimescaleDB/MySQL/MariaDB/SQL Server loopback and real-server cases, webhook, MQTT JSON/Sparkplug/custom names PASS at short/deep paths; one real database per foreground call, prebuilt binaries only.
Tutorial: docs/tutorials/024-context-in-your-database.md followed on simulator and real PostgreSQL, including sensor_key rename; exact independent joins/history on all five real SQL servers PASS, including every identifier renamed on MariaDB.
Fixes found by the gates: prerequisite source recovery pushed as 0d88a84; webhook CLI inventory and MQTT executable capability forwarding now match runtime declarations; smoke waits for a fixed per-worker receipt snapshot, with deadlines/loss/order/replay checks retained (13 harness tests PASS).
Limits: Windows native client verified; other native OS/hardware and production endpoints not exercised. Build-cache trim warns that fresh/third-party artifacts exceed its budget; protected artifacts and user state were preserved.

## Review
