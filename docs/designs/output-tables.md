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
2. **Content shipped under an old name by mistake.** On 2026-11-29 six schemas (influx-series,
   kafka-json, parquet-readings, uns-isa95, webhook-json, sparkplug-paths) shipped changed fields
   for a few hours under their old version. The old version keeps the content released first
   (what a site signed). The later content is recorded as its own fingerprint in the newer
   version's `[[replaces]] shipped`, so a contract pinned to it resolves to that newer version. A
   contract naming the old version without a fingerprint is read as the content released first.
3. **A contract cites the exact schema it was signed on**: `base = "<id>@<version>#<sha256>"`, the
   fingerprint of the schema's canonical (parsed) form, never the file's bytes. Its digest covers
   it. A schema whose content differs from the fingerprint is refused.
4. **The definitions log is the master copy**, as for rules: every signed contract version is an
   `OutputContractSigned` record (kind 40) and the schema it was signed on an `EdgeSchemaFrozen`
   record (kind 39); kind 41 is reserved for the stored answer a generated screen is made from.
   Signing goes through `output_contracts::seal_signed`; the contract in force for an output is
   `output_contracts::signed` (both in kyubi-collector), the only two doors. One signer at a time:
   the log's writer takes an OS file lock beside the log (`definitions.lock`) held from reading the
   version in force to the durable append, for every handle in every process on the machine. A
   signing carries the version its review was made on; when another was signed meanwhile it is
   refused as stale (review again). The log gives the version number (one past every number the
   output used), the same contract signed twice seals once, and a sign of several outputs is all
   or none (one append). A record stays readable by later builds: write limits apply when it is
   written, never when it is read, and a frozen schema is checked over its stored bytes. A store
   replays the log once, then reads only new records (`log_page_records` a page). A version out of
   order, a `before` that is not the version in force, or a record this build cannot read holds
   only its output, with why; versions accepted before it stay in force for the screens.
5. **The cache is never trusted.** `<state>/kokonoe/output-contracts/` (with `schemas/<sha256>.json`)
   is rebuilt from the log at start: a damaged or differing file is replaced, one output that
   cannot be written does not stop the others, and what is left out is said. A host takes a new
   contract only as the log seals it (the cache is repaired from the log when it differs); a
   contract file the log does not hold is moved aside (`not-in-log/`), said once, and its output
   refused with "re-sign it" until it is signed. A contract signed before contracts were sealed is
   such a file. The screens and the generator take a contract's schema as hosts do: the one the
   log froze.
6. **One output that cannot start is held with why**: a contract that does not resolve, a schema
   that does not read, a missing credential, settings the package refuses. Reading and every
   other output run. The library loads every schema it can; one that does not read is listed with
   why and holds only the contracts citing it ("re-sign on <newer>"). A held output is tried again
   when the outputs are started again (a restart, or an applied change that reloads them); it is
   not retried on a timer of its own (listed in docs/designs/architecture.md).
7. **Re-signing** a contract on a replaced version proposes the newer version's lines (field map
   applied). The lines with no place, and why a contract could not be moved at all (Kyubi then
   proposes afresh and the person's lines it does not carry are listed), travel with the proposal
   in the engine API (`OutputContractView.dropped`, `dropped_why`), never dropped silently. No web
   screen shows output contracts yet (the map screen is not built), so a person sees them only
   through the API until it is (listed in docs/designs/architecture.md). Where the newer schema's
   style is one of `fixed_type_styles` (a database table), a field whose type changes makes the
   re-sign wait for a versioned table (hole 46); whether the table exists is not checked, the style
   decides. Topics, series, paths and cards re-sign normally. Any earlier signed version can be
   signed again through review (`SetupEdit::ContractVersion`), pinning the site to it; never
   silently. A held output is signed again over its last version that replayed, the reason
   recorded with the new version (`recovers`): that is its way out.
8. **A line written to the layout's own column** is one whose part is the edge field's own `from`.
   One whose part the layout draws no column for is refused when the package reads its lines
   (describe, will-send and delivery), never skipped. Review (in the mapping engine, which knows
   no layout) does not refuse it yet; listed as a gap.
9. **Git**: contracts and their schemas go out with the rules through the one exporter (`kyubi rules
   export`), as the bytes they were sealed as, the schema under `<id>.v<version>.<fingerprint>`
   so two contents under one version never share a file; one that cannot go out is said and never
   stops the rules. The released fingerprints of the six new versions changed once more on this
   branch before merging (their `[[replaces]] shipped` entries were added); nothing was signed on
   the earlier values. Nothing imports from Git
   yet, for rules or contracts: a change arriving from Git as a proposal is not built.

## Not covered here (checked, left)

- `reading.unit` has no column in the shipped readings layouts: a mapped unit is not written to
  the readings table (it is in the model's point tables).
- InfluxDB and webhook write quality as the code (`Field::Quality`, layout.rs); their edge fields
  are now `integer`. The Kafka readings topic carries the sealed envelope, not the JSON body
  `kafka-json` names: that edge schema does not describe what the package writes (unverified
  beyond reading `kyubi-kafka/src/lib.rs` `records`).
- Non-SQL outputs have no agreement test yet (InfluxDB, webhook, Kafka, MQTT, Sparkplug,
  Parquet): their edge data was corrected by reading each writer.
