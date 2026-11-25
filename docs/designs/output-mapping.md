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
2. Mapping record, proposals from today's `shipped` and `context` layouts, and review/apply/seal.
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
