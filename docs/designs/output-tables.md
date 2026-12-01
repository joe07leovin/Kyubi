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

## Measures by number (thesaurus)

The measure is carried by the format itself (`readable-row@6`, `sql-row@6`), written only by the
CLR writer like every other cell (owner decision, hole 60; context/formats/README.md):

- **Every reading row holds its measure.** `measure_concept` (the meaning's permanent number),
  `measure_label` (its label in the output's language) and `measure_label_source` (the step that
  supplied it). The output's composition root gives the writer each channel's label and when it
  took effect, from the mapping rows (`MEASURE_LABEL`, `MEASURE_LABEL_SINCE`), as it gives the
  things its selection admits (`Writer::measuring`); the writer looks a reading's channel up
  once. A channel that measures no known meaning has none of the three (no value, never a loss).
  A label that changes later never changes a reading already written: each row keeps the label
  it was written under.
- **The labels table is a format table** (`[tables] labels`, its `[[label_field]]`s), written as
  `<table>_labels_v<version>`: one row per label a meaning and language had, beside the first
  reading of it the target does not hold yet, numbered in order (`sequence`, after the newest the
  table holds, read when the output opens) under the version of the labels written together
  (`version`, a digest of exactly what they hold), and dated when the label took effect
  (`since_ms`: the time of its `LabelInForce` record in the definitions log, sent with the label;
  never the output's clock, never a guess; docs/designs/thesaurus.md, "When a label took
  effect"). The current label is the highest number; the label a reading was shown under is in
  the reading itself, and the last one dated at or before its `observed_time_ms`. A label that
  comes back is a new row; the same label again adds nothing.
- **Two hosts never give two labels one number.** The meaning, language and number are the
  labels table's own key (the profile's `key` fields; the language a bounded text, `key_text` in
  crates/kyubi-sql-sink/rows.toml). The table is made as a keyed table
  (`context_current_prepare`) and its rows written by the profile's `keyed_put`, a plain insert:
  the second host's row is refused by the key, its whole batch fails (nothing of it written), and
  it opens again, reads the newest number anew and writes its label under the next one. A label
  row carried by a record already written (another host wrote the reading) is still written.
- **Version 4 rows stay as they are.** Rows written under `readable-row@4` or `sql-row@4` (and
  any `{table}_readings`, `{table}_labels` or `{table}_migrations` an earlier version made) are
  never altered, filled or rewritten: no ALTER, no UPDATE. They stay readable where they are; a
  saved `format` of version 4 or 5 is carried to version 6 once, as a recorded upgrade, and new rows
  go to the version 6 tables. Version 6 also writes the plant model's rows (`model_field`s).
- **A site-owned database** holds the labels table already, made by the site from the statement
  the output names when it refuses to open, as every other table of the format.

## Not covered here (checked, left)

- `reading.unit` has no column in the shipped readings layouts: a mapped unit is not written to
  the readings table (it is in the model's point tables).
- InfluxDB writes every record as the CLR writer's typed row under its `format`
  (`influx-row@3`): one line per row by the line protocol's write side
  (`kyubi_clr::influx_line::write`), the row's table its measurement (`readings`, `gaps`,
  `context_sets`), quality as its code, the audit set on every line (log genesis and position as
  tags, so a replay is the same point; log name, hash, format and contract as text fields);
  every other kind is declared not sent. Edge schema `influx-series@2` names the row's own
  fields; points written before (`kyubi_readings`, `kyubi_evidence`) stay as they are. Kafka and the webhook write every record through the CLR writer under the
  connection's `format` (`readable-json@2`, hole 60): quality as its code, the audit set
  (`kyubi-log` the log's name, `kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`,
  `kyubi-format`, `kyubi-contract`) in headers; gaps are written, every other kind is declared
  not sent with why. `kafka-json@4` and `webhook-json@4` take the profile's fields from one
  shared file (`context/edge/fields/readable-json.toml`) and keep only their own addressing; a
  contract signed on version 3 is refused and signed again.
- MQTT JSON writes every message through the same writer under its `format` (`readable-json@2`,
  edge schema `uns-isa95@2` from the same fields file): each reading's and gap's topic is its
  point's state topic from the site's map, byte for byte as before
  (`crates/kyubi-mqtt/tests/context_goldens.rs`); a context set goes out as one retained message
  per asset on the topic it always had, `kyubi/context/<log>/<asset id>` (tested against the old
  layout rule, `kokonoe_projection.rs`), and a topic the output no longer owns is cleared; a
  history recovery is declared not sent. Beside Sparkplug the same topics hold the layout's
  context documents, written by `Writer::documents` under `context-documents@1` (the publication
  layout's `[context]` section lays them out), byte for byte what the old layout render wrote.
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

PostgreSQL, TimescaleDB, MySQL, MariaDB and SQL Server write only these rows (hole 60): one
`format` setting (`readable-row@6` or `sql-row@6`), one table per profile table named
`<table>_<profile table>_v<version>` (`crates/kyubi-sql-sink/rows.toml`), keyed by the record's
log and position, the audit set as columns before the cells, each cell of the target's own type.
A new format version writes new tables; the old ones and every row in them stay as they are. The
evidence table keeps every position's sealed bytes (a kind the format declares not sent included),
so a replay is checked against it exactly as before. The lines never reshape a row (a field the
format does not write is not answered); they may rename the plant model's tables. The `layout`
setting is gone: `model` says whether the plant model's own tables are kept beside the rows
(carried from `layout`, a recorded upgrade). Edge schema `sql-context@3` names the row's fields.
A site-owned readings table (a layout with `existing = true`) is no longer written; its plant
model tables still are.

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
and counted as a loss when the row is confirmed (the destination's lost-value count in `kyubi
status`, with the first cause), not only shown on "Will send". A context record is written with the profile's context
fields, or refused as a loss; it is never a row of nulls.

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

## Held outputs (hole 41)

One output that cannot be prepared never stops the host. Its package may not resolve, its
settings may be refused, its credential may be missing, its output schema may not name its
signals, or its contract may not resolve. Any of these holds only that output. Reading and
every other output start.

- **A contract resolves only on its own version.** A contract signed on an edge schema version
  that this version of Kyubi does not have is never checked against another version. Its
  output is held, in plain words with the output's name: "lake was signed on an older form:
  sign it again" (a newer form, or a form this version does not have; an unsigned draft says
  "draft made on an older form"). The versions go to the program's log only. The same rule
  applies when a running output's contract is revised.
- **What else holds only the outputs it concerns.** A site `destination-host.toml` or
  `set-aside.toml` that cannot be read or parsed holds every output that reads it (the host
  keeps the shipped memory budget, and a held output waits with the shipped waits); a bad
  `[destinations.<id>]` section holds that output. An output schemas file (`schemas.toml`) that
  does not read holds every output; a definitions log that does not read holds the outputs
  `schemas.toml` names. Outputs beyond the worker budget (`max_source_workers`) are held, in
  configuration order, until it is raised and Kyubi restarted. A rules log holds an output whose
  package does not resolve (it may be one of its outputs); resolved without the rules
  capability, it leaves the rules host, saying once that the rules log does not deliver to it.
- **Reading as a whole, each output alone, on every path.** Start, a live reload, admitting a
  change (workspace apply, `connections review` and apply) and the screens' Test check reading
  as a whole and each output alone, with the same checks: a name of its own (an output named
  like a source, or like an earlier output, is held), its admission limits and runtime, its
  pinned package, credential declarations and delivery declaration. An unchanged output that
  cannot start never refuses a change elsewhere; an output a change adds or edits, or the one
  being tested, is checked and refused with why. "Will send" and "What arrived" resolve only
  their own output. A stop during a slow check is not waited on, and the program's exit waits
  for a check still running at most the publishing `shutdown_slack_ms`.
- **Plain words on the screens.** A held reason names the output and what to do, never an id,
  a version or a settings name; those go to the program's log with the reason.
- **Shown everywhere.** A held output shows its state `held` and its reason in the status
  snapshot, the site overview's outputs and the Site screen's Out tab ("held until fixed", a
  warning, never "failing" nor "working"), even if it has never connected. It keeps one face
  from held through recovered to held or stopped again.
- **Recovers on its own, with no restart.** A held output checks again after the site's
  `wait_max_ms` (`destination-host.toml`), on the blocking pool, never on the async workers.
  Checking again is not a restart and does not use the restart budget. Once the cause is fixed
  (signed again on this version, credential stored, settings corrected), it starts on its next
  check and delivers from its bookmark, on its own settings (the site's, once they read). It
  joins the host's one memory budget and worker budget (both fixed at start), and shutdown then
  waits for its confirmation deadline too. A site `destination-host.toml` fixed while it is
  held takes effect when it recovers, except the memory budget, which the log says takes
  effect after a restart. Stopped while held, it stops cleanly, and an earlier unclean finish
  stays unclean.
- **The screens use the exact version too.** "Will send", the proposal and a line edit use the
  edge schema the contract was signed on, by its exact version. A contract on another version
  shows its reason ("... sign it again") instead of a preview or a map, and takes no line edit; it
  is re-signed through the set-up's Check and sign.
- **Out of scope here:** retired edge-schema versions, proposals to move a contract onto a
  newer version, and sealing contracts in the definitions log. Each is designed separately.
