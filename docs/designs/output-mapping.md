# Output fit and mapping

Owner-approved feature. One page: what each output can carry, how Kyubi's model maps onto it, whether
it fits, and what actually landed. Design only; built after the owner has seen this page.

## 1. What an output can carry (card data)

Each output package's `card.toml` gets a `[target]` table. The card only names what it accepts;
the vocabulary (`reading`, `has_part`, `is_a`, `kind`, `current`, relationship names) comes from the
ontology pack, never from a list in code. The screens and the fit check read the card, nothing else.

```toml
# connectors/native-postgres/card.toml (SQL)
[target]
accepts = ["reading", "current", "kind", "has_part", "relationship"]
style   = "tables"                        # tables | topic | path | series (from the sink contract)
[[target.fields]]                         # proposed by the layout; the owner can change lines
name = "reading.value"     ; type = "double"     ; from = "value"
name = "reading.unit"      ; type = "text"       ; from = "unit"
name = "reading.time"      ; type = "timestamptz"; from = "time"
name = "machine.parent_id" ; type = "fk"         ; from = "has_part.parent"

# connectors/native-mqtt/card.toml (MQTT)
[target]
accepts  = ["reading", "kind"]             # no tree: a topic carries one value
style    = "topic"
topic    = "{group}/{site}/{area}/{machine}/{signal}"
[[target.fields]]
name = "payload.value" ; from = "value"
name = "payload.unit"  ; from = "unit"
name = "payload.time"  ; from = "time"
```

Adapters in scope: Postgres, MySQL, SQL Server, Timescale (tables); MQTT (topic); webhook (path);
Kafka (topic plus key); Influx (series: measurement, tags, fields).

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

## 2c. The schema library: three shelves

Today `setup_choices.schemas` has one category, "Standards" (isa95, isa88, isa95-isa88). That shelf is
the Kyubi model. The library gets three shelves, built as one piece with the mapping work:

```
 1 Namespace (UNS)            2 Kyubi model                3 Outputs
 how data arrives             what Kyubi knows             where data goes
+----------------------+     +----------------------+     +----------------------+
| Sparkplug B path     |     | ISA-95               |     | Postgres context     |
| ISA-95 UNS path      | ──► | ISA-88               | ──► | openMAINT (REST v3)  |
| OPC UA tree          |     | ISA-95 + ISA-88      |     | REST / JSON          |
| Porto's tag pattern  |     | your own types       |     | Kafka · MQTT · …     |
+----------------------+     +----------------------+     +----------------------+
       inbound contract (1→2)              outbound contract (2→3) = the mapping
```

1. **Namespace (UNS): the inbound contract.** It describes how data arrives: a Sparkplug B
   group/edge/device path, an ISA-95 UNS path, an OPC UA tree. The tag pattern a site confirms on
   Tags (on Porto, area/equipment/signal) can be saved as a namespace schema and reused at the next
   site. Placing tags is then the 1→2 mapping.
2. **Kyubi model:** today's Standards shelf, plus the owner's own types.
3. **Outputs: the outbound contract.** Target schemas: Postgres context, openMAINT, generic REST/JSON,
   Kafka, MQTT, and so on. An output's mapping (section 2) is made between a shelf-2 schema and a
   shelf-3 schema. Discovering a target (information_schema, CMDBuild classes) can save what it
   found as a shelf-3 entry.

Every entry is pack data: versioned, signed and reusable across sites, with no closed lists in code.
Users can add their own to any shelf; the upload card works on every shelf. Model › Schemas and the
set-up's Schema step show all three shelves, as the same Catalogue grid filtered by shelf.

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
2c. Schema library shelves: a `shelf` field in the pack data; save a confirmed tag pattern as a
    namespace entry; save a discovered target as an outputs entry; signed and versioned like other
    packs. The Catalogue grid in Model › Schemas and the Schema step filters by shelf.
3. The fit-check engine, unit tests, and hostile-input tests (huge, looping, unknown parts).
4. The sinks read the mapping instead of fixed layout code paths; byte-identical output for the
   proposed default.
5. Front door looks and edits; then the map screen, the fit cards, Decisions entries and What arrived.
6. A Cypress walk from adding the output through changing one line, Sign, and seeing it arrive;
   screenshots in v27 style; Windows, Linux and macOS; the affected run.

## Open questions for the owner

1. Should "loses" need a second person to sign, as writes do, or is one person enough?
2. How many recent rows or payloads should What arrived show by default (proposal: 10)?
3. Should Kyubi re-propose a mapping when the model grows, or only flag the gap in Decisions?
4. On a broken contract, should only that output pause, or the whole delivery queue behind it?
