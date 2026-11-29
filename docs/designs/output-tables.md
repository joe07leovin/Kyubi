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

## When a table's shape changes (hole 46)

Checked each time the output opens or its map changes, against the target's own catalog
(`readings_catalog_columns`: name, type, nullable). Decided by `crates/kyubi-sql-sink/src/versions.rs`;
every statement is dialect data, never code.

| On the target's readings table | What happens |
|---|---|
| A column the layout marks `added` is missing | Added in place, nullable (`readings_add_column`), as before |
| A column takes a wider type without losing a value (same type, larger width; or a widening the dialect lists in `readings_widen`) | Widened in place (`readings_alter_column`); no new table |
| A column the layout no longer writes takes NULL | Kept; new rows get NULL |
| A column's type changed, a required (NOT NULL) column is no longer written, or a new column cannot be added | **A new version:** `{name}_{shape}` (layout `[versions] table`, the shape digest of what the layout writes, so a site and its cloud copy name it alike) |

A new version:
- is created by the profile's own statements (so a TimescaleDB version is a hypertable);
- takes every live reading from the change on;
- gets the old table's rows copied across inside the database (`readings_copy`, each column
  `CAST` to its new type, a row already there skipped: repeatable after a crash or restart);
- leaves the old table exactly as it was, for whatever reads it;
- moves the stable view (`[versions] view`, `{readings}_now`) to itself, so readers of the view
  never move; readers of the old table are told, first in "What arrived": where readings now go
  and why;
- is refused plainly when its name is longer than the target allows (`identifier_bytes`, e.g.
  SQL Server 128 bytes): "choose a shorter output table name".

When a value cannot be converted (the copy fails), the copy is rolled back, the history stays in
the old table, "What arrived" says so with the database's reason, and live readings still go to
the new version.

Derived context tables follow the same rule through `changed_table` (derive.rs).

**Not built yet (hole 46, second piece):** replaying the history from the sealed log when the
database cannot convert it (that needs a written-ledger per table version, since a replay of
positions already in the shared evidence table writes nothing today, `profile.rs` put; and a
bookmark that pins the log against retention, with what retention already cut reported as a
named gap). A second change copies from the original table only, not from an earlier version.
MySQL, MariaDB and SQL Server have no `readings_catalog_columns` yet: a changed table there
still pauses the output with the reason, as before.

**Other outputs on a type change:** InfluxDB cannot change a field's type within a shard: the
field is written under a new name (a new edge version); Parquet writes the new schema into new
files (each file carries its own); Kafka's topic schema gets a new version (hole 47); none of
them rewrites what was sent.

## Not covered here (checked, left)

- `reading.unit` has no column in the shipped readings layouts: a mapped unit is not written to
  the readings table (it is in the model's point tables).
- InfluxDB and webhook write quality as the code (`Field::Quality`, layout.rs); their edge fields
  are now `integer`. The Kafka readings topic carries the sealed envelope, not the JSON body
  `kafka-json` names: that edge schema does not describe what the package writes (unverified
  beyond reading `kyubi-kafka/src/lib.rs` `records`).
- Non-SQL outputs have no agreement test yet (InfluxDB, webhook, Kafka, MQTT, Sparkplug,
  Parquet): their edge data was corrected by reading each writer.
