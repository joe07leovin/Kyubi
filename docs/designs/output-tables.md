# Output tables: one drawing (hole 42)

Found on the plant 2026-11-29: the database output paused on the contract its own set-up
signed ("contract broken: `reading.quality` was text, is now integer"). The table was drawn
twice: once in the package's layout (what it creates), once in the edge schema (what the
contract is made from and checked against). Reproduced by `crates/kyubi-bin/tests/pilot_walk.rs`.

## Rules

1. **Quality is a code at the root.** The central part `quality` is the class code every sealed
   record carries (`crates/kyubi-output-mapping/central.toml`). Its word is a label from the
   label file (`config/quality-words.toml`), never the part itself. An output that writes the
   word says so on its edge field: `described = "text"` (MQTT JSON, Sparkplug, Parquet).
2. **The layout is the one drawing of a table Kyubi makes.** `crates/kyubi-sql-sink/layouts`
   (`default.toml`, `context.toml`) draws the readings table. An edge field of that table says
   `layout_column = true`: it is written to the column the layout gives its part, never to a
   column named after the field (`site.name` is the `site` column, not a column `name`). Only a
   field a person renames on the map names its own column.
3. **A field says how the target describes it** when that differs from its type:
   `described = "integer"` for a time held as whole milliseconds (`source_time_ms`). The host's
   check compares the target's description with `described`, never loosening the type rule.
4. **One SQL vocabulary.** `context/edge/sql-context.toml` (version 2) is the one field set for
   PostgreSQL, TimescaleDB, MySQL, MariaDB and SQL Server; its `[native]` table holds every
   dialect's type names (they do not collide). `postgres-context` is gone.
5. **Kept, not copies:** `context-site.toml` (a site's own tables: `existing = true`, described as
   they are) and `context-renamed.toml` (a test layout).
6. **Agreement is tested.** `crates/kyubi-sql-sink/tests/edge_agrees.rs`: for every SQL package
   with a `sql.toml`, every shipped layout, every edge field whose part the readings table
   carries: the field says `layout_column`, and the type the dialect creates reads, through the
   edge `[native]` table, as the field's `described` type. A layout or edge change that breaks
   this fails the build, not the plant.

## When a table's shape changes (one rule, readings and derived tables alike)

- **A column added** (a newly mapped part, a renamed field): the table is widened in place, a
  nullable column added. Built for both: `readings_add_column` (profile.rs) and the derived
  tables.
- **A column's type changed or a column removed:** a new table, named with its shape
  (`changed_table`, derive.rs), filled from the sealed log from its own bookmark; the old table
  is left untouched for whatever reads it. Built for the derived context tables. **Not built
  for the readings table:** today its contract check pauses the output with the break ("contract
  broken: ..."), nothing is lost (the log holds it), and a person signs a new map. Building the
  versioned readings table with its own bookmark is the remaining part of this rule.

## Versions and where contracts live (after the code review of hole 42)

1. **An edge schema version never changes.** A change to its fields is a new version; the old one
   moves to `context/edge/retired/<id>@<version>.toml` and stays. Every released version's
   canonical fingerprint is recorded in `crates/kyubi-output-mapping/released.toml`; a changed or
   unrecorded version fails the build (`tests/released.rs`). The newer version names what it
   replaces (`[[replaces]] base`, with a field map when names moved).
2. **A contract cites the exact schema it was signed on**: `base = "<id>@<version>#<sha256>"`, the
   fingerprint of the schema's canonical (parsed) form, never the file's bytes. Its digest covers
   it. A schema whose content differs from the fingerprint is refused.
3. **The definitions log is the master copy**, as for rules: every signed contract version is an
   `OutputContractSigned` record and the schema it was signed on an `EdgeSchemaFrozen` record. The
   contracts folder (`<state>/kokonoe/output-contracts/`, with `schemas/<sha256>.json`) is a cache,
   rebuilt from the log at start and written on signing. A contract file the log does not hold
   (signed before this) is read as before and goes into the log at its next signing.
4. **One output that cannot start is held with why**: a contract that does not resolve, a schema
   that does not read, a missing credential, settings the package refuses. Reading and every
   other output run. The library loads every schema it can; one that does not read is listed with
   why and holds only the contracts citing it ("re-sign on <newer>").
5. **Re-signing** a contract on a replaced version proposes the newer version's lines (field map
   applied, lines with no place listed). If a field's type changes on a table that exists, the
   re-sign is refused until a versioned table can take it (hole 46). Any earlier signed version can
   be signed again through review (`SetupEdit::ContractVersion`), pinning the site to it; never
   silently.
6. **A line written to the layout's own column** is one whose part is the edge field's own `from`;
   one whose part the layout draws no column for is refused at review and at delivery, never
   skipped.
7. **Git**: contracts and their schemas go out with the rules through the one exporter (`kyubi rules
   export`). Nothing imports from Git yet, for rules or contracts: a change arriving from Git as a
   proposal is not built.

## Not covered here (checked, left)

- `reading.unit` has no column in the shipped readings layouts: a mapped unit is not written to
  the readings table (it is in the model's point tables).
- InfluxDB and webhook write quality as the code (`Field::Quality`, layout.rs); their edge fields
  are now `integer`. The Kafka readings topic carries the sealed envelope, not the JSON body
  `kafka-json` names: that edge schema does not describe what the package writes (unverified
  beyond reading `kyubi-kafka/src/lib.rs` `records`).
- Non-SQL outputs have no agreement test yet (InfluxDB, webhook, Kafka, MQTT, Sparkplug,
  Parquet): their edge data was corrected by reading each writer.
