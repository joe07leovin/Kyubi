# SQL foreign keys for the context layout
Status: BUILT (reviewer 2026-11-21: the relational layout exists; check for real FOREIGN KEY
constraints, add them as a layout option if missing)

Branch: main-work/sql-foreign-keys, from main. Never push to main.

## Why
crates/kyubi-sql-sink/src/context_layout.rs writes entity tables with `references`, but no SQL
output emits a FOREIGN KEY: joins work only by convention.

## Finding
The created context tables are temporal: keys `log, id, version` (one row per meaning). A
reference holds the target's `id` only, which is not unique in the target table, so a plain
FOREIGN KEY to it cannot hold.

## Build
1. Layout option `foreign_keys` (default on): for every entity of a created context table, an
   identity table `<table>_ids (log, id)` with that primary key, created first and filled with
   every id a row carries or a reference names (INSERT ... WHERE NOT EXISTS, in the same
   transaction, before the versioned rows). Each versioned table gets FOREIGN KEY (log, id) to
   its identity table; each reference FOREIGN KEY (log, reference) to the target's.
2. The FK clause is standard SQL; a dialect opts in with `{context_foreign_keys}` in its
   `context_prepare` (Postgres, TimescaleDB, MySQL, MariaDB, SQL Server). A link whose column's
   base type differs from the target id's is left off with its reason (SQL Server: NVARCHAR
   references, VARCHAR ids).
3. Destination-owned tables (`existing`) get no DDL, as today; tables created before this
   change keep their shape (`CREATE ... IF NOT EXISTS`).
4. Test on a real Postgres: information_schema.table_constraints and
   referential_constraints list the FKs; a join from points to assets returns the model.

## Don't
Rebuild the layout; touch kyubi-core or contract crates.

## Result

| Commit | What |
|---|---|
| b9c876ea | brief |
| b268af6d | `foreign_keys` layout option; identity tables `<table>_ids (log, id)`; FK clauses in the five profiles' `context_prepare`; identity rows first in each transaction; tutorial 024 section |
| (this) | reference types left as the schema gives them (changing them renamed derived tables); base-type check; SQL test simulator knows the placeholder and `_ids` tables; Result |

| Check | Result |
|---|---|
| Real Postgres 16.4 (podman), `context_references_are_real_foreign_keys` | information_schema: 6 FOREIGN KEYs (assets, parts, points → own `_ids`; parts.parent, parts.child, points.asset → `fixture_assets_ids`); join points→assets returns rows; a dangling reference refused ("violates foreign key") |
| Rendered DDL | Postgres, TimescaleDB, MySQL, MariaDB: all links; SQL Server: own-identity links, 3 references left out with reason |
| kyubi-sql-sink, native-postgres, native-mysql, native-sqlserver tests | pass |
| Decision | Temporal tables keep every version, so FKs point at identity tables, not at the versioned rows; `existing` tables and tables created earlier keep their shape; `foreign_keys = false` gives the earlier DDL |
| Affected run (head d993d9a3, 444 s) | 12 files, 4 touched, 7 affected: fmt, clippy, architecture, tests ok — PASSED |
