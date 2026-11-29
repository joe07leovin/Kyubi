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
  are `integer`. The Kafka readings topic carries the JSON body `kafka-json` describes, with the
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

## Rows from the CLR (hole 60)

A schema-bound target receives `kyubi_clr::output::TypedRow`: every column has a fixed declared
type and role (tag, field, time) from its write profile (`context/formats/*.toml`), the same for
every record. The row says which shape it is (`shape()`: a reading or a context set) and its
table (`table()`, from the profile's `[tables]`), so a SQL or Parquet sink never tells the two
apart by sniffing columns; each shape has at most one time column. PostgreSQL and Parquet write
`readable-row`, MySQL, MariaDB and SQL Server `sql-row` (no NaN), InfluxDB `influx-row` (no NaN,
no bytes column, no 8-bit column, the reading's time as the line's time, a context set over the
64 KB string-field limit a recorded loss). Each row profile names every target's own column
type (`[native.<target>]`) so no integer is cut: u8 is `smallint` in PostgreSQL, u64
`numeric(20,0)` in PostgreSQL, `BIGINT UNSIGNED` in MySQL and MariaDB, `DECIMAL(20,0)` in SQL
Server, `unsigned` in InfluxDB. The value goes to the column whose `kinds` take its kind; the other value columns
are typed nulls. A value that does not fit its column exactly is refused, never narrowed. A
non-finite number is kept where the profile says the target carries it, else written as no value
and reported as a loss with the row. A context record is written with the profile's context
fields, or refused as a loss; it is never a row of nulls.
