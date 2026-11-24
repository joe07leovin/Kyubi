# Lane: SQL current tables with real foreign keys

Branch `main-work/sql-current` from `main-work/relationship-remove`. Owner's choice (2026-11-23):
"Current tables + FKs" over views only or Postgres-only keys.

## Why not on the existing tables

The derived context tables keep history: one row per version, keyed (log, id, version), so an id
is not unique there and no database accepts a foreign key to it (and an unchanged member keeps its
first version, so a (log, id, version) key would not match either).

## What it does

- Layout data (`[derive.current]` in crates/kyubi-sql-sink/layouts/context.toml): beside every
  history table, one current table per entity (`{table}_current_{entity}`), one row per identity,
  PRIMARY KEY (log, id), and each reference a real FOREIGN KEY (log, ref) → the referenced
  entity's current table (log, id). Reference columns get the id's type (SQL Server compares
  declared lengths). A reference of an entity to itself stays logical (order inside one table
  cannot be guaranteed); references forming a cycle between entities are refused at load.
- Writes, inside the evidence transaction, in reference order: every current member upserted with
  referenced tables first (UPDATE guarded by valid_from, then INSERT … WHERE NOT EXISTS), then every
  member no longer current deleted with referencing tables first. No constraint is ever violated,
  deferred or not; a replay from an earlier position ends where the log ends.
- Per-kind views (`{table}_kind_{kind}`, e.g. `plant_kind_pump`) over the current asset table, one
  per kind the snapshot names, created before the transaction (MySQL, MariaDB and SQL Server end a
  transaction at DDL). A kind is written into a view only if it is plain words (letters, digits,
  space, - _ .); any other kind gets no view.
- Dialect templates (data): context_current_prepare, context_reference, context_kind_view for
  Postgres, TimescaleDB, MySQL, MariaDB (InnoDB) and SQL Server (CREATE OR ALTER VIEW). A profile
  without them writes no current tables.

## The readings link (owner: "Add it")

- A point register (`{table}_point_register`, layout data `register`) lists every channel a
  reading ever named, one row each, never removed. Each reading's channel is registered in the same
  transaction just before the reading (insert if absent): one extra keyed statement per reading.
- The readings table gets a real FOREIGN KEY (log_id, point_id) → register (log, id), added once at
  connect to a table that may already hold readings: existing rows are not checked (Postgres NOT
  VALID, SQL Server WITH NOCHECK, MySQL/MariaDB foreign_key_checks off for that one statement), new
  ones are. A reading of a tag nobody named is fine (its channel is registered); a reading is never
  refused or dropped because its signal was renamed or left the model.
- The current point table's (log, id) refers to the register too. Its id takes the readings' point
  column type (SQL Server compares declared types exactly).
- TimescaleDB: the same key as PostgreSQL. Proven on TimescaleDB 2.17.2 (built from source against
  PostgreSQL 16 here): added NOT VALID to a hypertable already holding readings (old rows kept,
  unchecked); new readings checked in a new chunk and in an old one; unknown channel refused; the
  exact statement Kyubi sends runs twice harmlessly.
- Cost per reading: one register write the first time a channel is read, none after: the output
  remembers the channels committed to the register (a channel registered in a transaction that rolls
  back is forgotten and sent again). Every reading then pays only the database's key check.
- A destination that owns its tables (the layout, or any context table, `existing`) gets no register,
  current table or view: Kyubi creates, alters and deletes nothing there.
- Current table names carry the entity's shape digest (`{table}_current_{entity}_{shape}`), as the
  history tables do: a pack that changes an entity's attributes gets a new table, never a write into
  a table without the new column. The register and the kind views keep stable names.

## What it costs (measured, PostgreSQL 16 and TimescaleDB 2.17.2, inside the database)

100,000 readings, 200 channels, one statement each as the output writes them, three rounds:

| table | without | with register write + key check | extra per reading |
|---|---|---|---|
| plain PostgreSQL | 20–22 µs | 34 µs | +13 µs |
| Timescale hypertable | 38–41 µs | 55–70 µs | +16–29 µs |

That measured a register write on every reading; the output now sends it only for a channel's
first reading, so the steady cost is the key check (a lookup in a register of one row per channel:
200 channels, 56 kB). Over the network each statement also costs a round trip; the first-reading-only
rule removes that round trip for every later reading. Adding the key at connect is instant (existing
readings are not re-checked). Storage: one row per channel.

## Proof

- sql-sink `current_tables`: two machines and a "feeds" link, then a context without the tank and
  the link, then a replay of both: run on SQLite with foreign_keys on (checked per statement):
  counts (flows, kinds set, pump view, tank view) 1,2,1,1 → 0,1,1,0 → … → 0,1,1,0. A cycle is
  refused; a self reference has no constraint.
- The same statements on a real PostgreSQL 16 (throwaway cluster): same counts, five FOREIGN KEY
  constraints in pg_constraint (flow → asset ×2, part → asset ×2, point → asset), and an insert of a
  flow to an unknown machine is refused (fixture_current_flow_log_downstream_fkey).
  (`KYUBI_CURRENT_TABLES_DUMP=<file>` writes the statements for such a run.)
- sql-sink `every_reading_refers_to_a_registered_channel…` (SQLite, keys on): three readings (two
  named signals, one unnamed tag) register three channels; a reading of an unknown channel is
  refused; after the tank leaves the model its reading and channel stay.
- The same on PostgreSQL 16 with the dialect's own statements: a reading stored before the key
  existed is kept (constraint added NOT VALID), known channels go in, an unknown one is refused
  (fixture_context_readings_point_fk), 7 FOREIGN KEY constraints in all.
  (`KYUBI_REGISTER_DUMP=<file>` writes the statements for such a run.)
- The installed connectors' conformance suites (PostgreSQL, MySQL, SQL Server, InfluxDB, webhook)
  pass; their simulated database (crates/kyubi-sql-sink/tests/database_fixture.py, simulator.py) now
  understands the current-table, view and readings-key statements by the dialect's own templates,
  only for the names the layout gives them.
- sql-sink `register_tests`: three readings of one channel send one register write; after a rollback
  the channel is registered again.
- MySQL, MariaDB and SQL Server templates are written but not run against a server here (none in
  this container); their smoke suites (connectors/native-*/smoke*.toml) are the next proof.

## Open

- The Relationships screen's "In the database" panel names the history tables only; it could name
  the current tables and kind views too (UI: Codex).
- Proof (rule 16): affected run at 3c970a22 (base origin/main-work/test, 113 crates): fmt, clippy,
  architecture, web ok; tests fail only on the collector NTFS test (fixed on
  main-work/collector-test-fs) and kyubi-source-process `a_package_that_stops_early…` (passes alone).
