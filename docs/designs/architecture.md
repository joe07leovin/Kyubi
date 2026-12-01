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
(owner-approved) Outputs translate nothing: the host runs the CLR writer (kyubi-sink-translate over kyubi_clr::writer) and hands each output finished packets (Bytes, Row, Metrics, or Sealed bytes from `Envelope::to_wire`) through kyubi-output-contract and kyubi-output-runtime. One graph guard (`outputs_reach_no_model`) reads `cargo metadata` and fails any crate marked `kind = "output"` whose dependencies reach kyubi-core (`log_root = true`); there are no exemptions and no pending list. Design: [clr-boundary.md](clr-boundary.md).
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

## What is missing and what must change

The list of holes (what is missing and what must change, by part) is [tasks/known-holes.md](../../tasks/known-holes.md).

## Runtime architecture (target)

Reviewed 2026-11-29 against the code (`architecture-map.md`). The target is structured like a
language runtime: many wire languages around one model, one runtime, one bus, one trust root.
Three corrections from review are built in: the sealed log is the single order of truth (records
are stored and replayed, not executed); the engine bus is pull-based and replayable, not
publish/subscribe; and a sites layer (edge, standby, Nexo) is part of the runtime.

```
 ┌─ LANGUAGE LAYER ──────────────────────────────────────────────────────────────────────┐
 │ Language profiles (data, versioned, fingerprinted): read section decodes wire → model;│
 │ write section encodes model → wire. Sparkplug B · OPC UA · Modbus · S7 · FINS · BACnet │
 │ · DNP3 · IEC-104 · MQTT JSON · HTTP/REST · SQL rows · Kafka · Parquet · CSV · Avro …   │
 │ Decoder registry (packages register decoders, a profile picks one).                    │
 │ Encoder: OutputRecord → EncodedMessage | TypedRow | MetricList (only the CLR builds).  │
 │ Profile verifier: every profile type-checked against the model at signing.             │
 └──────────────────────────────────────┬────────────────────────────────────────────────┘
 ┌─ MODEL LAYER ────────────────────────▼────────────────────────────────────────────────┐
 │ Sealed record: typed value, source time, quality class, log id, position, hash.        │
 │ Central schema: thing, part, kind, reading, relation, value kind (versioning rules for │
 │ what a type change means for old records). Edge schemas: fields + addressing.          │
 │ Dictionary: numbers in reserved blocks, words per language, relations by number.       │
 └──────────────────────────────────────┬────────────────────────────────────────────────┘
 ┌─ RUNTIME LAYER (kyubi run) ──────────▼────────────────────────────────────────────────┐
 │ Sealed log (WAL): the single order of truth; append, encrypt, replay, retention tier,  │
 │   disk reserve. Definitions log: signed agreements, frozen schemas, profiles, rules.   │
 │ Loader: signed packages, pins, binding policy (package version ↔ agreement ↔ ABI).      │
 │ Process host: adapters as child processes over versioned pipe protocols; one output    │
 │   never stops the host; shared budgets; restart budgets.                               │
 │ Engine bus: each engine steps over the logs it reads from its own position, rebuilds   │
 │   from checkpoint + replay, seals only its declared kinds; a governor slows, pauses or │
 │   sheds engines. Engines: health · rules · formula · learning · decisions · evidence.  │
 │ Delivery: agreement gate → describe/drift → encode (profile pinned by the agreement)   │
 │   → send. Security: capabilities, signed agreements, signed approvals, audit.          │
 │ Secrets: one credential port, providers as data.                                       │
 └──────────┬──────────────────────────┬──────────────────────────────┬──────────────────┘
 ┌─ SERVICES ▼─────────┐  ┌─ WRITE PATH ▼────────────┐  ┌─ SITES LAYER ▼────────────────┐
 │ Front door + web    │  │ Gateway: signed policy,  │  │ Edge boxes · warm standby     │
 │ Ask (local/cloud)   │  │ lease + fence, drivers,  │  │ (replica import, take-over,   │
 │ Generators          │  │ read-back, write log,    │  │ fence) · Nexo copies, cross-  │
 │ (FUXA, Ignition,    │  │ kill switch from records │  │ site rules, precedence,       │
 │ Grafana)            │  │                          │  │ reconciliation, number blocks │
 └─────────────────────┘  └──────────────────────────┘  └───────────────────────────────┘
 ┌─ BASE ────────────────────────────────────────────────────────────────────────────────┐
 │ Ports (*-contract): source · sink · write · engine · credentials · observation         │
 │ Libraries: core · fs · wal · config · process · security · retry                      │
 └───────────────────────────────────────────────────────────────────────────────────────┘
 Packages: adapters, profiles, packs — signed, versioned, pinned.
 Rules, each enforced by a guard: only the language layer touches a wire; only the bus
 reacts; only what is signed is trusted.
```

### Order of work (dependencies first)

Holes are in `tasks/known-holes.md`; NEW items are added there as holes 70-74.

1. Guards cover dependency closure and `include_str!`, and run in every runner (67, 27).
2. Safety and secrets: signed approvals (63), preview environment (64), one secrets port (56).
3. Agreements and edge schemas sealed in the definitions log with digests (65, 53).
4. Profile verifier (70).
5. Outputs encode through CLR profiles pinned by the agreement (60; with 55, 58, 50, 49, 47).
6. Inputs decode through the CLR; decoder registry (2, 68).
7. Written bus contract (71), then learning, decisions and the evidence hub become engines (1).
8. Package signing and a loader with binding policy (72; with 38, 21).
9. Published host↔package ABI policy and a compatibility matrix test (73).
10. Split the god crates, isolate business ingress, host survives a failed output or a full
    disk (66, 41, 57).
11. Replay and trace: replay any log range through an engine or profile offline; trace ids
    from wire to output (74).
12. Sites layer: fencing, Nexo precedence, retention tier (31, 33, 34).
