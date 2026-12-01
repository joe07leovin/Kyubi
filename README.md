# Kyubi

**Kyubi turns a plant's old, siloed knowledge into reusable context.** It reads machines,
business systems and documents, works out what every signal *is* and how things relate, keeps
all of it in one sealed, encrypted log, and serves the same plant model to people, rules,
learned models and other systems — in whatever schema each of them speaks.

[Install](docs/install.md) · [Get started](docs/getting-started.md) · [Tutorials](docs/tutorials) · [Designs](docs/designs/v27/README.md) · [Plan](tasks/ROADMAP.md) · [Open items](tasks/known-holes.md)

## How it fits together

```mermaid
flowchart TB
  subgraph Sources["Plant, business systems and documents"]
    PLC["PLCs / SCADA<br/>OPC UA · Sparkplug · Modbus …"]
    BIZ["Business systems<br/>openMAINT · Tulip · SAP · any SQL"]
    DOC["Documents<br/>manuals · DEXPI · P&IDs · notes"]
  end
  PLC --> AD["Adapters (plugins, own processes)"]
  BIZ --> AD
  AD --> CLR["CLR — the only converter<br/>wire ⇄ typed reading"]
  DOC --> DE["Document engine"]
  CLR --> LOG[("Sealed log<br/>the only write side · chained · encrypted")]
  DE --> LOG
  LOG --> BUS["Engine bus"]
  subgraph Engines["Engines (plug into the bus)"]
    R["Rules"] --- M["Maths"] --- N["Naming"]
    C["Context<br/>(ontology hub)"] --- L["Learning"] --- F["Formulas / KPIs"] --- G["Generator"]
  end
  BUS --- Engines
  Engines --> LOG
  LOG --> RS["Read sides<br/>trend · names · schemas · rule book · kept"]
  RS --> API["Engine API<br/>Look / Change"]
  API --> UI["Screens · Ask"]
  API --> FACE["REST · GraphQL · gRPC"]
  LOG --> OUT["Outputs (plugins)<br/>SQL · MQTT · Kafka · webhook · alerts"]
  LOG --> NEXO["Nexo cloud<br/>many sites · cross-site rules · vault"]
  UI -. "changes need approval" .-> LOG
```

- **One model, many schemas.** ISA-95, a data lake layout, your own — each output picks one; rename a
  machine once and every schema follows.
- **Context is evidence plus approval.** Tag behaviour (FFT, CUSUM, response), PLC programs,
  drawings and documents propose meaning; a person confirms (one click per group); every change is
  sealed with who and why.
- **Any KPI is a formula, as data.** OEE, OTIF, energy per m³ or your own: defined in a pack or
  asked for in plain words, computed per machine, line or site, usable in rules and charts.
- **Writes are guarded.** Limits, a second person's approval signed with their own security key
  (PIN, over exactly what the screen shows), expiry, read-back, "written" vs "reached";
  simulators only until a site decides otherwise.
- **Everything is data.** Adapters, schemas, packs, templates and limits are replaceable without a
  rebuild; architecture tests keep the layers apart.

## Working now

- Install as a service on Windows, Linux (.deb/.rpm), macOS (.pkg), container and Helm; browser
  first-run wizard; a lost password reset by `kyubi people reset` on the box (a one-time link, the person sets their own); signed self-update with roll-back and bounded downloads; deploy scripts and a starter historian.
- 37 adapter packages (one `card.toml` each under connectors/). Plant in: OPC UA, OPC DA,
  MQTT and Sparkplug B, Modbus, Siemens S7, Rockwell CIP, Mitsubishi MC, Omron FINS, IEC 104,
  BACnet, DNP3, MTConnect. Data in: HTTP in and fetch, Telegraf, any SQL database. Business
  systems: openMAINT, eMaint, Tulip, Maximo, SAP, generic REST. Out: PostgreSQL, MySQL,
  MariaDB, SQL Server, TimescaleDB, InfluxDB, Parquet, Kafka, MQTT JSON, Sparkplug B, webhook,
  notifications. Also: Kyubi to Kyubi link, virus check, write suggestions.
- Rules from plain sentences (Ask, Claude or a local model), two-person approval, running live,
  "would have fired" replay, alert actions.
- Store changed readings with a configurable deadband and heartbeat, account for repeats in sealed
  receipts, and compress bounded blocks before encryption; current values keep fresh evidence.
- Group confirmation of tag names; custom schemas; trend charts and tables as installable
  visualisers; maths engine (plausibility, CUSUM, FFT); encryption at rest.

Being built: the engine split (R1), the write path end to end, the document engine, the learning
engine. See [open items](tasks/known-holes.md).

With the screen capability installed, document/read/learning services run independently of
HTTP being enabled or restarted. HTTP attaches to their existing ports.

## For builders

Read [rules.md](rules.md) and [WANT.md](WANT.md); lanes live in [tasks/lanes](tasks/lanes).
Every change passes `python tools/affected.py`; every merge also passes the dependency read and
the hard-coded-limit scan. Non-Cargo inputs have reviewed owners and focused checks in
[the selection map](.github/affected.toml); unclassified inputs refuse the gate. Use
`python tools/affected.py --list --path config/documents.toml` on a build machine to preview
selection without building. [Selected checks](docs/tutorials/selected-checks.md) explains it.
