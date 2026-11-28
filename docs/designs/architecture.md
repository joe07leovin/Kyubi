# Kyubi architecture on one page (owner reference, 2026-11-28)

Kyubi turns a plant's scattered knowledge (live signals, drawings, PLC programs, documents,
business systems) into one model of numbered meanings, and serves it back to every system in
that system's own language. One program per site (the edge box); Nexo joins the sites.

```
 SOURCES                         EDGE BOX (one program, roles switched on per box)                OUTPUTS
 PLCs · brokers · SCADA  ─┐   ┌──────────────────────────────────────────────────────────────┐ ┌─ databases
 business systems        ─┼─► │ 1 IN       adapters (installed packages) → translation core   │ │  Kafka · files
 files · Telegraf        ─┘   │            each wire language ↔ the one model                 │ │  Grafana
                              │ 2 LOG      sealed log: every reading, gap, answer, signed      │ │  SCADA screens
 drawings · PLC programs ───► │ 3 CONTEXT  ontology numbers · languages · naming · documents   │─┤  business systems
 PDFs · workbooks             │            drawings · decisions · evidence hub · learning      │ │
                              │ 4 RULES    sentence → draft → test → approve → fires           │ │
                              │ 5 OUT      output map → each output's language · generator     │─┘
                              │ 6 WRITES   proposed → a person approves → sent → receipt       │──► PLCs, systems
                              │ 7 DOOR     signed-in API → web screens · terminal · Ask        │
                              └───────────────────────────┬──────────────────────────────────┘
                                                          │ sealed link (signed, encrypted)
                              NEXO: replica of every site · cross-site rules · vault · fleet
```

Rules every part keeps: the shared core names no protocol or vendor (guard tests); vendors are
data profiles over generic readers; every list shown is a pack's data, never a closed set in
code; meaning is a number, words are labels; nothing reaches the plant without a person's
signed approval; numbers never move.

## The translators ("like the CLR") and the buses

```
 TRANSLATORS: each language is a two-way profile to the one model; nothing translates pairwise
   wire languages   kyubi-clr: JSON/text/CSV shapes, binary layouts, line protocol, flags, labels
                    (HTTP, FINS, IEC 104, plant sources use it; MQTT/Sparkplug moving onto it)
   output languages output map + generator templates: model -> SQL tables, Influx, Kafka,
                    SCADA files, dashboards
   rule language    kyubi-rules-lang: a sentence <-> a rule on the model
   human languages  label files per language on the numbers (en, pt, de); words in, labels out
   standards        DEXPI, B2MML, BatchML, QUDT... imported once into numbers (seed ontology)

 BUSES: parts meet only through these, so each part can be swapped
   engine bus       kyubi-engine ("like a universal serial bus"): an engine says which logs it
                    reads and which record kinds it seals; engines never call each other.
                    On it today: rules, formula (maths), health guard; documents as a read side.
   sealed log       the record stream every engine and output reads; the single order of truth
   site broker      kyubi-broker: Kyubi's own MQTT broker (first slice: writer lease, witness)
   sealed link      box <-> box and box <-> Nexo, signed and encrypted
   parked           NATS between boxes (after the pilot)
```
Gaps: learning, decisions and the context hub are called directly, not engines on the bus yet;
only three engines are. Decision and drawing engines are pure libraries (no bus needed).

## The parts, with their crates (132 on main)

| Part | What it does | Crates |
|---|---|---|
| Foundation | files, WAL, encryption, secrets, settings, limits, leases, templates | kyubi-fs, kyubi-wal, kyubi-strict, kyubi-security, kyubi-credentials, kyubi-config, kyubi-retry, kyubi-lease(-contract), kyubi-health, kyubi-package, kyubi-sandbox, kyubi-expr, kyubi-formula, kyubi-templates, kyubi-protocol, kyubi-payload |
| Contracts | the seams parts meet at | kyubi-adapter-contract, kyubi-context-contract, kyubi-command-contract, kyubi-history-contract, kyubi-observation-contract, kyubi-rules-contract, kyubi-engine-api |
| 1 In | host for adapter processes; generic readers; protocol libraries; the translation core | kyubi-host, kyubi-source-process, kyubi-plant-source, kyubi-push-source, kyubi-connectors, kyubi-clr, kyubi-fins, kyubi-iec104, kyubi-mqtt, kyubi-sparkplug, kyubi-opcua-common, kyubi-http-common, kyubi-websocket-framing, kyubi-ingest-json, kyubi-business, kyubi-integration, native-* readers, template-source, template-business |
| 2 Log | sealed log, history, trends, value profiles | kyubi-collector, kyubi-history, kyubi-trend, kyubi-profiler |
| 3 Context | the model: ontology numbers, naming, mapping, documents, drawing engine, decision engine, evidence hub, learning, Ask | kyubi-context, kyubi-context-hub, kyubi-syntax, kyubi-names, kyubi-l5x-names, kyubi-plcopen-names, kyubi-cx-names, kyubi-mapping-csv, kyubi-mapping-xlsx, kyubi-register-map, kyubi-schema-choices, kyubi-documents, kyubi-drawing, kyubi-decisions, kyubi-learning, kyubi-promotion, kyubi-ask, kyubi-context-bench |
| 4 Rules | rule language and engine | kyubi-rules-lang, kyubi-rules-engine |
| 5 Out | output map, writers, SCADA and dashboard generator | kyubi-output-mapping, kyubi-sink-context, kyubi-sink-process, kyubi-sql-sink, kyubi-data-sql, kyubi-http-sink, kyubi-kafka, kyubi-parquet, kyubi-generator, kyubi-presentation, native-* writers, template-sink |
| 6 Writes | command gateway, approval, protocol writers | kyubi-command, kyubi-command-inbox, kyubi-command-mqtt, kyubi-gateway, kyubi-write-process, kyubi-opcua-write, kyubi-sparkplug-write, native-*-write, native-write-suggest |
| 7 Door | signed-in API, screen reads, terminal; web/ is the React app | kyubi-front-door, kyubi-http-authorization, kyubi-screen-reads, kyubi-engine, kyubi-tui |
| Roles and program | what a box runs, switched on per box; Nexo and the link | kyubi-role-screen, kyubi-role-rules, kyubi-role-generate, kyubi-role-deploy, kyubi-role-exports, kyubi-role-workbook, kyubi-role-terminal, kyubi-role-central, kyubi-nexo, sealed-link, kyubi-broker, kyubi-core, kyubi-base, kyubi-bin |

Placed by reading: In, Log, Context, Rules, Out, Door, the drawing and decision engines.
Placed by name only (check before relying on it): kyubi-broker, kyubi-core, kyubi-base,
kyubi-presentation, kyubi-promotion, kyubi-integration.

## The model inside Context
See docs/designs/ontology-map.md: three layers (plant facts, site words and concepts, the
shared numbered ontology ONT-001) over pinned public standards.

## Built vs not yet
- Built and on a real plant: in (Sparkplug), log, naming, documents (DEXPI, PDF text, PLC),
  drawing preview, decisions for links, rules from sentences, SQL/Influx outputs, web screens.
- Built, proven on made-up sites only: most adapters, writes with approval, SCADA generation,
  Nexo replica, first live rule.
- Not yet: link history in time-series stores, ISA-95/88 objects as concepts, language words
  in and labels out, picture drawings (after the pilot), the owner's network (after the pilot).
