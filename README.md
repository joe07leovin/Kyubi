# Kyubi

**Kyubi turns a plant's old, siloed knowledge into reusable context.** It reads machines,
business systems and documents, works out what every signal *is* and how things relate, keeps
all of it in one sealed, encrypted log, and serves the same plant model to people, rules,
learned models and other systems — in whatever schema each of them speaks.

[Install](docs/install.md) · [Get started](docs/getting-started.md) · [Tutorials](docs/tutorials) · [Designs](docs/designs/v27/README.md) · [Plan](tasks/ROADMAP.md) · [Open items](tasks/known-holes.md)

## How it fits together

```
 Plant & business systems      Documents (manuals, DEXPI, P&IDs, notes)
        │ wire bytes                     │ files
        ▼                                ▼
 Adapters (own processes) ──► CLR: the only converter      Document engine
        │                        wire ⇄ typed reading             │ evidence
        ▼                                                        ▼
 ══════════════  SEALED LOG — the only write side (chained, encrypted)  ══════════════
        │ only what changes
        ▼
 ENGINE BUS: rules · maths · naming · context (ontology hub) · learning · generator
        │
 Read sides (trend, names, schemas, rule book, kept…) ──► Engine API (Look / Change)
        │
 Screens · Ask · REST/GraphQL/gRPC · outputs (SQL, MQTT, Kafka, webhook, alerts) · cloud (Nexo)
```

- **One model, many schemas.** ISA-95, a data lake layout, your own — each output picks one; rename a
  machine once and every schema follows.
- **Context is evidence plus approval.** Tag behaviour (FFT, CUSUM, response), PLC programs,
  drawings and documents propose meaning; a person confirms (one click per group); every change is
  sealed with who and why.
- **Any KPI is a formula, as data.** OEE, OTIF, energy per m³ or your own: defined in a pack or
  asked for in plain words, computed per machine, line or site, usable in rules and charts.
- **Writes are guarded.** Limits, a second person's approval, expiry, read-back, "written" vs
  "reached"; simulators only until a site decides otherwise.
- **Everything is data.** Adapters, schemas, packs, templates and limits are replaceable without a
  rebuild; architecture tests keep the layers apart.

## Working now

- Install as a service on Windows, Linux (.deb/.rpm), macOS (.pkg), container and Helm; browser
  first-run wizard; signed self-update with roll-back; deploy scripts and a starter historian.
- 24 adapter packages (OPC UA, Sparkplug B, MQTT, Modbus, IEC 104, FINS, BACnet, DNP3, REST in,
  any SQL database in, openMAINT, eMaint, Tulip, Maximo, SAP; SQL, InfluxDB, Kafka, webhook,
  email/Teams/Slack out).
- Rules from plain sentences (Ask, Claude or a local model), two-person approval, running live,
  "would have fired" replay, alert actions.
- Group confirmation of tag names; custom schemas; trend charts and tables as installable
  visualisers; maths engine (plausibility, CUSUM, FFT); encryption at rest.

Being built: the engine split (R1), the write path end to end, the document engine, the learning
engine. See [open items](tasks/known-holes.md).

## For builders

Read [rules.md](rules.md) and [WANT.md](WANT.md); lanes live in [tasks/lanes](tasks/lanes).
Every change passes `python tools/affected.py`; every merge also passes the dependency read and
the hard-coded-limit scan.
