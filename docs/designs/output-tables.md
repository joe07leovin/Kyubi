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

## Not covered here (checked, left)

- `reading.unit` has no column in the shipped readings layouts: a mapped unit is not written to
  the readings table (it is in the model's point tables).
- InfluxDB and webhook write quality as the code (`Field::Quality`, layout.rs); their edge fields
  are `integer`. The Kafka readings topic carries the JSON body `kafka-json` describes, written
  from the signed lines the host sends with every batch (the package declares Mapped), with the
  sealed record in headers (hole 47).
- Every non-SQL output has an agreement test (`crates/kyubi-bin/tests/output_agrees.rs`): each
  package's own encoder, its bytes read back in the target's terms, compared with its edge schema.

## A new edge schema version and signed contracts

A new version of an edge schema changes what its fields mean on the wire (hole 47:
`kafka-json@2`, `webhook-json@2`, `sparkplug-paths@4`). A contract or mapping signed for the old
version is refused, never carried over (`Contract::check`, contract.rs; `source.rs` for inbound),
and the Outputs screen shows the reason: "made for kafka-json@1, not kafka-json@2; the edge schema
changed, sign the mapping again". Nothing is lost while it waits: the log holds every reading and
the output resumes from its bookmark once the new mapping is signed.

Inbound contracts are not touched by `sparkplug-paths@4`: a source's contract cites its own schema
(`source-<name>@N`), made from the shipped schema's address and levels only, and v4 changed only
the outbound quality and time descriptions (test:
`an_outbound_only_edge_change_leaves_a_signed_inbound_contract_good`, source_tests.rs). When a
source's own schema does change, its contract is refused with "the edge schema changed, re-sign
the contract" and a person signs it again on the source's map page.

A Kafka package installed before `kafka-json@2` served `kyubi-envelope-v1`; the new one serves
`kafka-json@2` only, so the package review refuses it while the old one is installed (a served
shape dropped, `Compatibility::preserves`). Remove the old package, install the new one and set
the output up again; the log keeps every reading meanwhile.
