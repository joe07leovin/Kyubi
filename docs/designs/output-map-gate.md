# Output map gate: rows 30 (technical design, 2026-11-29)

Status: design, to be built by Claude. Found on the plant: a database output stopped.

## What happened
1. An SQL output delivered for days with no signed map.
2. A set-up sign that only added another output signed a **first map for the database too**
   (`keep_contracts`), base `postgres-context@1` (since hole 42: `sql-context@2`, one field set for every SQL database).
3. Before each batch the gate asks the target to describe the map's fields. It asks for the
   map's **logical objects** (`area`, `machine`, `reading`), but a context-layout database
   writes **entity tables** (`assets_history`, `points_history`...). Nothing matches, every
   field "is gone", delivery pauses.
4. Even with the right names, a first map's tables do not exist until the writer creates
   them, and the gate pauses before the writer runs.

## Decisions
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

## Describe: what every output answers (hole 49, built 2026-11-29)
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

Not built yet (hole 62 in docs/designs/architecture.md): Kafka's schema registry (with its own
login, and its compatibility mode deciding drift), Kafka's `max.message.bytes` and write
rights, InfluxDB 3 (SQL `information_schema`), a Parquet catalog schema, free disk space on a
folder, and showing `unchecked` on a screen (the contract view carries it; no screen reads the
contract view yet).

## Found while building (2026-11-29 04:00)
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

## Tests (flow tests with real parts, docs/designs/interop.md rule 4)
- An output delivering with no map; a set-up sign adds a second output: both keep delivering.
- The first output's map is signed on its page: its tables are created, delivery continues
  under it, rows land in the mapped columns.
- A mapped column dropped by hand: that output pauses with "gone"; the other keeps going.
- The MQTT output describes its topics; a screen generated from its map receives live values.
- Every output package passes the describe check (one test over all cards).
