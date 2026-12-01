# Output fit and mapping

Owner-approved design (2026-11-25). Part of it is built; the table below says which, checked
against the code on 2026-11-29. The rest of the page is the design, not a description of the code.

| Built | Not built (hole) |
|---|---|
| The fixed central schema (`crates/kyubi-output-mapping/central.toml`) | Sealing a contract change in the log (who, digest before and after, fit); today it is a file plus a log line (in the screens build, main-work/setup-compact) |
| The edge-schema library (`context/edge/*.toml`, plain TOML with a version) | Signed edge schemas (53) |
| Card `[target]` with `accepts` and `style`, `edge_schema` at the card's top level | The contract name reaching the receiver in rows or payloads (50) |
| Contract JSON (`base = "<id>@<version>"`, version, losses, direction, `[[table]]`; digest computed) | Describe for Kafka, InfluxDB, webhook and Parquet: today the host holds them (49) |
| Review, apply and the fit check | Decisions entries for a broken contract or a loss (Re-map / Restore, Map it / Accept) (51) |
| The drift gate before each batch, "contract broken: ..." pausing only that output, in order (SQL and MQTT describe their targets) | An openMAINT output profile, and a test where a removed class pauses delivery (52) |
| "What arrived" paging (`config/output-mapping.toml`) | Per-table row reads in "What arrived" |

Columns of a table Kyubi makes are drawn once, by the output's layout:
output-mapping.md. How a package describes its target and translates logical fields
to physical ones: output-mapping.md.

## 1. What an output can carry (card data)

Each output package's `card.toml` gets a `[target]` table. The card only names what it accepts;
the vocabulary (`reading`, `has_part`, `is_a`, `kind`, `current`, relationship names) comes from the
ontology pack, never from a list in code. The screens and the fit check read the card, nothing else.

```toml
# connectors/native-postgres/card.toml (as built)
edge_schema = "sql-context"          # the default edge schema; the owner can swap it

[target]
accepts = ["tree", "reading", "current", "kind", "has_part", "relationship"]
style   = "tables"                   # tables | topic | path | series | cards
```

The fields and their columns are not in the card: they come from the edge schema and, for a table
Kyubi makes, from the output's layout (output-mapping.md).

Cards with `[target]` today: PostgreSQL, MySQL, MariaDB, SQL Server, TimescaleDB (tables); MQTT and
Sparkplug (topic); Kafka (topic plus key); webhook (path); InfluxDB (series); Parquet (path).

## 2. Mapping, Kyubi to output

Per output, one mapping record: model part → output field. Model parts: site, area, machine, signal,
relationship, kind, value, unit, time. Today's `shipped` and `context` layouts stop being code paths.
Each becomes the proposed mapping Kyubi offers when the output is added.

```
Output › test-db › Mapping                                           [ Save mapping ]
+--------------------------------+          +----------------------------------------+
| Kyubi model                    |          | test-db (PostgreSQL)                   |
|  Site      Porto Plant  ───────┼──────────┼─► site.name                            |
|  Area      Pumping      ───────┼──────────┼─► area.name                            |
|  Machine   P-101        ───────┼──────────┼─► machine.name                         |
|  has part  P-101 ⊂ Pumping ────┼──────────┼─► machine.parent_id (FK)               |
|  Signal    speed        ───────┼──────────┼─► reading.signal                       |
|  Value     1482         ───────┼─ ─ ─ ─ ─ ┼─► reading.value_num   changed · yours  |
|  Unit      rpm          ───────┼──────────┼─► reading.unit                         |
|  Time      source time  ───────┼──────────┼─► reading.time                         |
|  Kind      Pump         ───────┼──────────┼─► kind.name                            |
+--------------------------------+          +----------------------------------------+
  Proposed by: context layout · one line changed by you · Review shows the change before it applies
```

The dashed line is one the owner changed; tint marks it as changed (no border state). Clicking a
right-hand field lists the model parts that fit its type. Saving goes through review → apply →
sealed, like every other change. The sealed record names who changed it, the mapping digest before
and after, and the fit result at that moment.

```toml
# mapping record (kept per output, sealed on apply)
output  = "test-db"
base    = "context"                         # the proposal it started from
digest  = "…"                               # of the lines below
[[line]]  part = "value" ; field = "reading.value_num" ; by = "owner"
```

## 2b. The mapping is the contract

The mapping is the contract between Kyubi and the output. It is versioned, reviewed, applied and
sealed. Each delivery batch carries its contract version (`contract = "test-db@4"`), so a receiver
and an audit can tell which shape every row or payload was sent in.

**Both sides propose lines.** Kyubi reads its own side from the model. It reads the target side from
the target itself wherever the target can describe itself:
- SQL: `information_schema` (tables, columns, types, FKs)
- openMAINT / CMDBuild REST v3: its classes, attributes and domains
- Kafka / JSON: a declared schema, or the registry's schema

Lines are proposed where both sides match by name, type or ontology meaning. The owner confirms them.

**Drift is checked on either side before each delivery batch.**
- **Target side:** the target no longer has a mapped class, table or field, or a type changed. The
  output pauses with "contract broken: `machine.parent_id` is gone", never sends a wrong shape, and
  a Decision appears (Re-map / Restore on the target).
- **Kyubi side:** the model grew. The fit check shows what the contract doesn't carry (section 3).

The checks stay bounded: the target's description is cached per contract version, and refetched
on a refusal or after `describe_every` (a setting).

### Worked example: openMAINT, the first REST profile

A profile as data over the generic REST output (rules item 13: no openMAINT code), proposed from
openMAINT's own classes:

| Kyubi model | openMAINT (CMDBuild v3) |
|---|---|
| site | a card in `Site` |
| area | a card in `Building` (proposed from their classes; the owner may pick `Floor`) |
| machine | an `Equipment` card |
| has part | a relation in a domain (e.g. `BuildingEquipment`) |
| kind | an `Equipment` subclass (`Pump`, `Motor`, …) |
| readings | attributes on the card (latest value, unit, time) |
| rule action | a `Work order` card, created only after a person approves it through the existing write policy |

`connectors/native-http-json-write/profiles/openmaint.toml` holds the class, attribute and domain
names, and the REST paths (`/services/rest/v3/classes/{class}/cards`, `/domains/{domain}/relations`).
Tests run against a fake CMDBuild v3 server that serves classes, attributes and domains, and records
cards and relations. They cover a broken contract (a class removed) pausing with the reason.

## 2c. One central schema, edge schemas around it

There is **one central schema**: Kyubi's canonical model of things, parts, kinds, readings and
relations. It's fixed and always present. It's not in the library, and nobody chooses it.

**Every other schema is an edge schema**, kept in one library and usable inbound or outbound:
ISA-95, ISA-88, a company's own, Sparkplug paths, OPC UA trees, openMAINT classes, the Postgres
context layout, REST/JSON shapes. Each is a two-way profile to the central schema: pack data,
versioned, signed and reusable across sites. There are no closed lists in code, and users can add
their own (an upload, a confirmed tag pattern, or a discovered target such as information_schema or
CMDBuild classes, saved as an edge schema).

```
   inbound edge schemas            central schema             outbound edge schemas
 +----------------------+      +--------------------+      +----------------------+
 | Sparkplug paths      |      | things · parts     |      | ISA-95 UNS (MQTT)    |
 | OPC UA tree          | ═══► | kinds · readings   | ═══► | Postgres context     |
 | Porto's tag pattern  |      | relations          |      | openMAINT classes    |
 | documents, messy     |      | (fixed, always on) |      | REST / JSON · Kafka  |
 | names                |      +--------------------+      +----------------------+
 +----------------------+
        ingress mapping (sealed contract)      egress mapping (sealed contract)
```

- **Ingress** = an edge schema plus a mapping into the central schema. That includes unstructured
  input (documents, messy names): Kyubi proposes, and a person confirms. Placing tags on Tags is
  this mapping.
- **Egress** = the central schema plus a mapping out to an edge schema: every output, as in
  sections 1–2.
- **Both mappings are sealed contracts** (section 2b): versioned, drift-checked, and "contract broken"
  pauses the flow.
- **The UNS is just one egress.** The company picks its edge schema (ISA-95, or its own). Wording
  change for the build: today's set-up "Schema" step (pack isa95) becomes "How your UNS output looks".
  The screens change at build time, not now.
- **Adapter cards name their default edge schema**, and it can be swapped:
  `edge_schema = "sparkplug-paths"` on Sparkplug in, `edge_schema = "sql-context"` on SQL outputs.
  Model › Schemas shows the one library, as the same Catalogue grid filtered by direction.

## 3. The fit check

It runs at Check and sign, on every mapping apply, and on every model change (a new kind, a new
relationship, a new level). It compares what the model holds with each output's `accepts` and mapped
fields. There are three states, each shown by tint:

```
+ test-db ---------------------+  + plant-mqtt ------------------+  + archive ---------------------+
| Takes everything             |  | Loses: has part, area        |  | Can't take it                |
| 9 parts mapped               |  | Sign anyway: loss recorded   |  | needs a time field; none     |
|                              |  | [ See what is lost ]         |  | mapped  [ Fix mapping ]      |
+------------------------------+  +------------------------------+  +------------------------------+
   sage tint                         gilt tint                          signal-red tint
```

"Loses" lets Sign go ahead and records the loss in the sealed sign record. "Can't take it" refuses
Sign for that output, with the reason. A model change that one output would lose appears in
Decisions: "P-101's new relation `feeds` won't reach plant-mqtt", with Map it / Accept the loss.

## 4. What arrived (read-only, bounded)

On the output's screen, below the map, a "What arrived" panel shows what actually landed:
- SQL: tables, row counts, FK links, and the latest 10 rows per table (read through the output's own
  read-only connection, with limits from settings).
- MQTT, webhook, Kafka, Influx: the last N payloads as sent, with topic or path and time; N comes from
  settings.

## What breaks (rules item 14)

- A huge or looping mapping (a line chain, or more than `max_lines` lines) is refused at review, never
  half applied.
- An output whose card has no `[target]` table falls back to today's layout with "fit unknown" shown,
  never "takes everything".
- A server that refuses the mapped shape (a missing column, a type mismatch) shows as "can't take it"
  on the next Test or delivery, with the server's reason.
- A mapping saved while the model changes is checked again against the model at apply time, and is
  refused if stale.
- "What arrived" never writes. If its read fails, it says so; it doesn't hide the panel.

## Build steps

1. Card `[target]` schema plus a validator, and contract tests per adapter card (8 adapters).
2. Mapping record as a versioned contract, proposals from both sides (`shipped` and `context` layouts,
   target self-description), review/apply/seal, the contract version on each batch, and drift checks
   before each batch.
2b. The openMAINT REST profile as data, with a fake CMDBuild v3 server for its tests.
2c. Edge-schema library: one pack kind for every edge schema, `edge_schema` on the adapter cards,
    saving a confirmed tag pattern or a discovered target as an edge schema, and the central schema
    fixed in the engine (not a pack). The Schema step becomes "How your UNS output looks".
3. The fit-check engine, unit tests, and hostile-input tests (huge, looping, unknown parts).
4. The sinks read the mapping instead of fixed layout code paths; byte-identical output for the
   proposed default.
5. Front door looks and edits; then the map screen, the fit cards, Decisions entries and What arrived.
6. A Cypress walk from adding the output through changing one line, Sign, and seeing it arrive;
   screenshots in v27 style; Windows, Linux and macOS; the affected run.

## Answers (architect, owner has seen the design)

1. **Second signer:** none by default. The loss list is recorded in the signed contract. Where the
   site's existing approval policy requires a second signer, that mechanism applies; no new rule.
2. **What arrived:** 50 by default (`[arrived] default`), with a hard upper bound (`[arrived] max`),
   paged after that.
3. **Model growth:** Kyubi proposes a new mapping and never applies it by itself. The proposal is a
   contract change in Decisions; the old contract keeps running until the new one is signed.
4. **Broken contract:** only that output pauses. Its deliveries wait in order behind the break
   (nothing skipped or reordered), the log keeps everything, and it resumes from its bookmark once a
   fixed contract is signed. Every other output keeps delivering.
5. **Sharing:** across the owner's own sites by default. Across customers only as a pack the owner
   explicitly exports; the export shows what it contains and refuses any site names, tags or values
   (schema only). Nothing is shared automatically.

---

## Output map gate: rows 30 (technical design, 2026-11-29)

Status: design, to be built by Claude. Found on the plant: a database output stopped.

### What happened
1. An SQL output delivered for days with no signed map.
2. A set-up sign that only added another output signed a **first map for the database too**
   (`keep_contracts`), base `postgres-context@1` (since hole 42: `sql-context@2`, one field set for every SQL database).
3. Before each batch the gate asks the target to describe the map's fields. It asks for the
   map's **logical objects** (`area`, `machine`, `reading`), but a context-layout database
   writes **entity tables** (`assets_history`, `points_history`...). Nothing matches, every
   field "is gone", delivery pauses.
4. Even with the right names, a first map's tables do not exist until the writer creates
   them, and the gate pauses before the writer runs.

### Decisions
1. **The package translates, not the core.** Only the output package knows how a logical
   field (`area.name`) lands physically (which table, which column). `describe(objects)`
   answers in the map's own terms: for each logical field it reports the physical column's
   type when that column exists. The core gate keeps comparing logical fields only.
2. **A map is provisioned before it is checked.** When a map is cited for the first time (or
   a table is renamed), the package creates or adds what the map needs (`CREATE ... IF NOT
   EXISTS`, nullable new columns), then describes. "Gone" means something that existed and
   vanished, or a create the target refused.
3. **A set-up sign never signs another output's map.** An output the person did not add or
   edit in that draft keeps its signed map, or none, as it was. A first map for an existing
   output is proposed on the output's map page and signed there, by a person.
4. **An output package that delivers must describe its target.** A card check across all
   output packages fails the build when one cannot (the MQTT package cannot today: the
   live-values output waits on this).
5. **Consumers read the map, not a copy.** The FUXA pack takes its topic template and field
   names from the output's signed map, through the generator's `outputs` view (as Grafana
   does); a fixed topic format in a pack is refused by the pack check.

### Describe: what every output answers (hole 49, built 2026-11-29)
Decision 4 is built. Every output whose card has `[target]` answers "describe yourself"; the
architecture guard reads the cards and fails when one does not
(`every_output_with_a_contract_describes_its_target`). An answer says two things:

1. **Can it deliver.** The target is there and this login may use it: the SQL catalog answers;
   the InfluxDB bucket is listed for this token; the Parquet folder is made and takes and gives
   up a probe file (`.kyubi-probe-<process id>`, written and removed on every describe, so a
   folder watcher sees it), or the bucket answers HEAD for these keys. A target that does not answer is retried like a
   failed delivery for `describe_patience_ms` (config/output-mapping.toml), then the output
   pauses with the reason (no person is needed for a blip; a silence is said).
2. **The mapped fields, each with where its answer comes from** (`DescribedField.source`):
   - `target`: the target described it, with its own type name. Checked, type included.
   - `created`: the target keeps no schema before data arrives (an InfluxDB key not written
     yet, a readings column the writer adds): the first write creates it. Never "gone".
   - `self_made`: the target cannot describe itself (an MQTT broker, Kafka without a registry,
     a webhook receiver with no schema named, Kyubi's own Parquet files). The field passes,
     and the output's contract view lists it under `unchecked`: never "takes everything".
   `self_made` and `created` skip the type check (there is no target type to compare) and are
   reported as unchecked in the contract view; no screen shows that yet (pilot path).
   A field outside any container (`time`, `point`) is answered too; the host asks only about
   containers but checks every line.
3. **Only what the writer really writes.** A package that does not take the contract's lines
   (no `mapped` capability: Parquet, Sparkplug today) answers only the lines its writer really
   honours (Parquet's setup lines, Sparkplug's metric fields, the quality under its renamed
   property when an operator renamed it); a line naming another field is left unanswered, so
   the check says it is gone. Kafka, webhook and InfluxDB take the lines and answer from the
   body they shape: their readings layout reshaped by them (`mapped::apply`), read by
   `mapped::emitted` (JSON paths) or `mapped::influx_emitted` (`tag.`/`field.` keys), the same
   fields the encoded body holds. Exactly three functions say what a body holds and are the
   only sources for a `self_made` answer from the contract's lines: `mapped::emitted`,
   `mapped::influx_emitted` (also read by InfluxDB's per-line `mapped::influx_keys`) and
   `kyubi_payload::wire::emitted` (MQTT JSON); no package keeps its own copy, and the
   architecture guard (`what_a_body_holds_has_exactly_three_answers`) refuses a fourth. Of two
   lines for one part the body holds only the last, so
   only the last is answered. `crates/kyubi-bin/tests/it/output_agrees.rs` ties emitted, the real
   body's keys and the package's Describe answer, both ways, for all three. Every package that
   answers describe itself runs `conformance::describe_claims_only_what_is_written` in its
   tests (a package that takes lines must answer the last line's field for a part with two
   lines and not the first; one that does not must answer the written line and not the
   second), and the architecture guard requires it (its own negative self-test shows a call in
   a comment, a string, un-awaited or in an ignored test is not counted).
4. **Message outputs answer from their write profile (hole 60).** Kafka and the webhook write
   every record through the CLR writer (`kyubi_clr::writer::Writer`); the signed lines no longer
   reshape their body, so they no longer take the lines (no `mapped` capability). Their answer is
   the profile's own fields (`Compiled::emitted`, read by `Writer::answered`), which replaced
   `mapped::emitted` as the first of the three answers; a line whose field the profile does not
   write is not answered.

Per output:
- **SQL**: the catalog (`catalog_columns` in each dialect's `sql.toml`); a Kyubi-made readings
  column not there yet is `created`.
- **InfluxDB**: questions in `connectors/native-influxdb/describe.toml` (Flux) about the
  measurement the readings are written to: its tag keys, and each field key with the type its
  newest value has (another measurement holding the key with another type is no break). A key
  held with a type other than the one written is reported, so the check sees the conflict. The
  containers are the line-protocol kinds (`tag.`, `field.`); a line is answered only where the
  body holds its part under that line's own key and kind. Paths are joined under the
  endpoint, so a proxy prefix is kept.
- **Webhook**: the receiver's own OpenAPI document when the setup's `schema` names one
  (`https://host/openapi.json#/components/schemas/Body`): only on the endpoint's own host and
  scheme, read with the delivery's token, at most `max_bytes`, `$ref`s followed inside the
  document only and at most `max_ref_depth` deep, nested properties read by full path at most
  `max_nesting` levels and `max_fields` in all, kept by ETag. A mapped field the schema lacks
  is not answered, so the check says it is gone. Without a schema: `self_made`. Either way
  only the fields the body really holds are answered.
- **MQTT JSON and Sparkplug**: `self_made` (a broker keeps no schema); Sparkplug only for the
  metric fields it writes.
- **Parquet folder and S3**: reachable and writable, then `self_made` for the columns its setup
  lines write.
- **Kafka**: the topic exists with partitions and no error for this login; `self_made` for the
  fields its write profile writes.

Not built yet (hole 62 in tasks/known-holes.md): Kafka's schema registry (with its own
login, and its compatibility mode deciding drift), Kafka's `max.message.bytes` and write
rights, InfluxDB 3 (SQL `information_schema`), a Parquet catalog schema, free disk space on a
folder, and showing `unchecked` on a screen (the contract view carries it; no screen reads the
contract view yet).

### Found while building (2026-11-29 04:00)
- Decision 3 is built (main-work/output-map-gate): a sign leaves a running, untouched output
  without a first map.
- Decisions 1 and 2 are bigger than a name lookup. The database map's fields are logical
  (`area.name`, `machine.name`, `reading.value`), but the context writer stores entity tables
  (`assets_*`, `parts_*`, `points_*`, `flows_*`): an area and a machine are rows of the asset
  tables at their level, a reading is a row of the readings table. There is no one-to-one
  field-to-column match to look up. So the check moves into the package: the writer already
  computes, from the signed lines, every table and column it will write (`Names::apply`,
  `layout.project`); the package checks those exist (creating the ones a first or renamed map
  needs), and answers the gate per logical field from that. The edge schema gains, per field,
  the entity and column it is written to, so the answer is data, not code. To build next, with
  the flow test below.

### Tests (flow tests with real parts, docs/designs/interop.md rule 4)
- An output delivering with no map; a set-up sign adds a second output: both keep delivering.
- The first output's map is signed on its page: its tables are created, delivery continues
  under it, rows land in the mapped columns.
- A mapped column dropped by hand: that output pauses with "gone"; the other keeps going.
- The MQTT output describes its topics; a screen generated from its map receives live values.
- Every output package passes the describe check (one test over all cards).


---

## Output tables: one drawing (hole 42)

> (owner-approved) Delivery superseded by clr-boundary.md: the package receives finished packets from the host and never calls kyubi_clr.
>
> (owner-approved) What changes here: a schema-bound target receives kyubi-output-contract's TypedRow with its ModelSchema (clr-boundary.md §3.4), drawn once host-side from the edge schema, in place of `kyubi_clr::output::TypedRow`.

Found on the plant 2026-11-29: the database output paused on the contract its own set-up
signed ("contract broken: `reading.quality` was text, is now integer"). The table was drawn
twice: once in the package's layout (what it creates), once in the edge schema (what the
contract is made from and checked against). Reproduced by `crates/kyubi-bin/tests/it/pilot_walk.rs`.

### Rules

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
6. **Agreement is tested.** `crates/kyubi-sql-sink/tests/it/edge_agrees.rs`: for every SQL package
   with a `sql.toml`, every shipped layout, every edge field whose part the readings table
   carries: the field says `layout_column`, and the type the dialect creates reads, through the
   edge `[native]` table, as the field's `described` type. A layout or edge change that breaks
   this fails the build, not the plant.

### When a table's shape changes (one rule, readings and derived tables alike)

- **A column added** (a newly mapped part, a renamed field): the table is widened in place, a
  nullable column added. Built for both: `readings_add_column` (profile.rs) and the derived
  tables.
- **A column's type changed or a column removed:** a new table, named with its shape
  (`changed_table`, derive.rs), filled from the sealed log from its own bookmark; the old table
  is left untouched for whatever reads it. Built for the derived context tables. **Not built
  for the readings table:** today its contract check pauses the output with the break ("contract
  broken: ..."), nothing is lost (the log holds it), and a person signs a new map. Building the
  versioned readings table with its own bookmark is the remaining part of this rule.

### Measures by number (thesaurus)

- **Readings name their measure by number** (`measure_concept`). Its label, in the output's
  language, is in the labels table (`{table}_labels`): one row per label a meaning and language
  had, numbered in order (`sequence`) and dated when the label took effect (`since_ms`: the time
  of the label's `LabelInForce` record in the definitions log, sent with the label; never the
  output's clock, never a guess; docs/designs/thesaurus.md, "When a label took effect"). The
  current label is the highest number; the label a reading was shown under is the last one dated
  at or before the reading's `observed_time_ms`, and for a reading older than the meaning's first
  row, that first row's label (the label in force when Kyubi first knew the meaning). A label
  that comes back is a new row. Two hosts that open at once cannot give two labels one number:
  the meaning, language and number are the table's key, the loser's insert is refused, and it
  writes its label under the next number when it opens again.
- **No labels table, the label stays with the reading.** An output whose tables are the site's
  (`existing`), or whose profile cannot create the table (`context_current_prepare`), writes
  `measure_label` and `measure_label_source` in each reading beside the number
  (`labels_kept_apart`, current.rs). Never a bare number with its label lost.
- **Older readings tables.** A readings table written before the number existed has
  `measure_label` (and `measure_label_source`) filled and no `measure_concept`. When the output
  opens, `measure_concept` is added and filled where it resolves: the reading's channel measures
  that meaning now and the reading's label is that meaning's current label. Each fill is said in
  what arrived and in the program's log (`backfill_measures`, profile.rs). It runs once per
  channel: each channel's fill is recorded as done in the migrations table (`{table}_migrations`,
  one row per channel, named by a digest of the channel), so a later open fills nothing again for
  it and a channel mapped later is still filled at its first open. The two label columns
  are kept, never dropped: older rows keep their text; on an output with a labels table new rows
  leave them empty.
- **History split, said.** A reading whose stored label is not its channel's current label (the
  label changed before this version, or the channel measured another meaning then) cannot be
  resolved from what the table holds: it keeps only its label and no number. A query by
  `measure_concept` misses those rows; read them by `measure_label`. A labels table made before
  the rows were numbered (no `sequence`, `since_ms`) is not read: drop it and the output makes it
  again.

### Not covered here (checked, left)

- `reading.unit` has no column in the shipped readings layouts: a mapped unit is not written to
  the readings table (it is in the model's point tables).
- InfluxDB writes quality as the code (`Field::Quality`, layout.rs); its edge fields are
  `integer`. Kafka and the webhook write every record through the CLR writer under the
  connection's `format` (`readable-json@2`, hole 60): quality as its code, the audit set
  (`kyubi-log` the log's name, `kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`,
  `kyubi-format`, `kyubi-contract`) in headers; gaps are written, every other kind is declared
  not sent with why. `kafka-json@4` and `webhook-json@4` take the profile's fields from one
  shared file (`context/edge/fields/readable-json.toml`) and keep only their own addressing; a
  contract signed on version 3 is refused and signed again.
- Every non-SQL output has an agreement test (`crates/kyubi-bin/tests/it/output_agrees.rs`): each
  package's own encoder, its bytes read back in the target's terms, compared with its edge schema.

### A new edge schema version and signed contracts

A new version of an edge schema changes what its fields mean on the wire (hole 47:
`kafka-json@2`, `webhook-json@2`, `sparkplug-paths@4`). A contract or mapping signed for the old
version is refused, never carried over (`Contract::check`, contract.rs; `source.rs` for inbound),
and the Outputs screen shows the reason: "made for kafka-json@1, not kafka-json@2; the edge schema
changed, sign the mapping again". Nothing is lost while it waits: the log holds every reading and
the output resumes from its bookmark once the new mapping is signed.

### Rows from the CLR (hole 60)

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

### Held outputs (hole 41)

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
