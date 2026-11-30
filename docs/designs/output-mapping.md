# Output fit and mapping

Owner-approved design (2026-11-25). Part of it is built; the table below says which, checked
against the code on 2026-11-29. The rest of the page is the design, not a description of the code.

| Built | Not built (hole) |
|---|---|
| The fixed central schema (`crates/kyubi-output-mapping/central.toml`) | Sealing a contract change in the log (who, digest before and after, fit); today it is a file plus a log line (in the screens build, main-work/setup-compact) |
| The edge-schema library (`context/edge/*.toml`, plain TOML with a version) | Signed edge schemas (53) |
| Card `[target]` with `accepts` and `style`, `edge_schema` at the card's top level | The contract name reaching the receiver in rows or payloads (50) |
| Contract JSON (`base = "<id>@<version>"` with the edge schema's `fingerprint`, the pinned `format` (`cite`, `digest`), version, losses, direction, `[[table]]`; digest computed; a pin that no longer holds pauses the output, hole 60) | Describe for Kafka, InfluxDB, webhook and Parquet: today the host holds them (49) |
| Review, apply and the fit check | Decisions entries for a broken contract or a loss (Re-map / Restore, Map it / Accept) (51) |
| The drift gate before each batch, "contract broken: ..." pausing only that output, in order (SQL and MQTT describe their targets) | An openMAINT output profile, and a test where a removed class pauses delivery (52) |
| "What arrived" paging (`config/output-mapping.toml`) | Per-table row reads in "What arrived" |

Columns of a table Kyubi makes are drawn once, by the output's layout:
[output-tables.md](output-tables.md). How a package describes its target and translates logical fields
to physical ones: [output-map-gate.md](output-map-gate.md).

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
Kyubi makes, from the output's layout (output-tables.md).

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
