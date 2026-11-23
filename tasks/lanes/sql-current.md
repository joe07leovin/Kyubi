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

## Proof

- sql-sink `current_tables`: two machines and a "feeds" link, then a context without the tank and
  the link, then a replay of both: run on SQLite with foreign_keys on (checked per statement):
  counts (flows, kinds set, pump view, tank view) 1,2,1,1 → 0,1,1,0 → … → 0,1,1,0. A cycle is
  refused; a self reference has no constraint.
- The same statements on a real PostgreSQL 16 (throwaway cluster): same counts, five FOREIGN KEY
  constraints in pg_constraint (flow → asset ×2, part → asset ×2, point → asset), and an insert of a
  flow to an unknown machine is refused (fixture_current_flow_log_downstream_fkey).
  (`KYUBI_CURRENT_TABLES_DUMP=<file>` writes the statements for such a run.)
- MySQL, MariaDB and SQL Server templates are written but not run against a server here (none in
  this container); their smoke suites (connectors/native-*/smoke*.toml) are the next proof.

## Open

- The Relationships screen's "In the database" panel names the history tables only; it could name
  the current tables and kind views too (UI: Codex).
