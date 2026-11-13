# 024 — Context arrives in the database as tables
Status: BRIEF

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

## Review
