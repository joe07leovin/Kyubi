# Kyubi

Kyubi collects data from PLCs and business systems, seals readings in a local
tamper-evident log, and delivers sealed data to MQTT, Sparkplug B and Kafka.
Context connects readings with assets, meaning, documents and tickets. Approved
writes use a separate execution path and independent readback; uncertain writes
are never automatically retried. The write gateway is currently simulator-qualified.

Every adapter, in or out, is an installed package behind one contract; the engine
knows no protocol. Working today against simulators: OPC UA, Modbus (PLC4X),
IEC 60870-5-104 and Omron FINS in; MQTT JSON, Sparkplug B and Kafka out. PostgreSQL, MySQL,
SQL Server, InfluxDB and a webhook receive readable, queryable rows beside the sealed evidence. An existing Telegraf, or any system that can post JSON, can push readings in. An outage
is logged once per point with one "still down" record per source, never per retry.
Schema and naming come from data packs (ISA-95, ISA-88, ISA-5.1 or a company's own),
and a bench scores how well names are guessed. What a kind of machine has is a dictionary pack
of plain sentences, and a setpoint is told apart from a reading when the name says so. Names the builders already wrote are read from PLC project
files as proposals that show their source. One smoke run installs, runs, kills,
verifies and resumes every package. A new adapter starts from a template
([guide](docs/adapter-starter-kit.md)) and every adapter states the versions it speaks. Business systems (CMMS, ERP)
have their own read-only template with tested field mapping. Published names (topics, payload keys, export columns, quality words) and every package profile are data a site can replace without a rebuild, reviewed and pinned by hash. Secrets are references, never stored values.
Business native reads and approved business actions remain in progress.

[Install](docs/install.md) · [Get started](docs/getting-started.md)

## Architecture

Today:

```mermaid
flowchart LR
    PLC[PLCs / systems] --> AD[Source packages] --> WAL[(Sealed local log)] --> EG[Destination packages] --> MQ[MQTT / Sparkplug / Kafka]
    CX[Context packs] -.-> WAL
    GW[Write gateway — simulator only]
```

Working since 2026-11-19: one model for every wire language (profiles compiled into
tables); Ask drafts a rule from a sentence and checks it, nothing runs until approved; the
rules engine reads sealed values and seals its results back into the log, surviving process
kills without duplicates ([ADR 0040](docs/adr/0040-rules-ask-signing-web.md)); Nexo, the
central verified copy, joined to plants over the sealed link; the web app's Home, Sources,
Value, Model and Approvals screens in the owner's design.

Planned, in the order given in [WANT.md](WANT.md): the shared protocol layer and the Sparkplug
reader on it; 25-30 adapters each way built in batches from the starter kit; names from
operator-screen files; a locked context edition with evidence counts; database and warehouse
destinations; write rules through the command gateway with two signers; Ed25519 signing and
roles; passwords typed in the set-up form, kept in a secret store.

## Main commands

- `kyubi run` — collect configured sources into the sealed log.
- `kyubi read` — inspect recorded values and gaps.
- `kyubi verify` — verify the log's integrity.
- `kyubi status` — inspect observed runtime status.
- `kyubi open` — open the retained local operator interface.
- `kyubi adapters` — review, install and list adapter packages.
- `kyubi connections` — configure, review and test installed-source connections.
- `kyubi browse` — list a source's points to review and paste; never subscribes.
- `kyubi mapping` — export, check and import the tag mapping.
- `kyubi model` / `kyubi ontology` — show what the mapping says the plant is made of, and the words it lacks.
- `kyubi kokonoe` — deliver sealed data without starting collection.
- `kyubi replica` — import acknowledged sealed data into a local replica.
- `kyubi settings` — show or revise runtime settings.
- `kyubi rules` — draft and check a rule proposal from a sentence.
- `kyubi nexo` / `kyubi sites` — run the central verified copy; see the sites it holds.
- `python tools/smoke/run.py` — smoke-test every installed package against a simulator.
- `python tools/build_setup.py -- python tools/stress/run.py --case template-store-forward` — count store-and-forward delivery through load, outages and owned collector kills; [rehearsal guide](docs/tutorials/026-stress.md).

## Guides

- [Adapter connection setup](docs/adapter-connection-setup.md)
- [Business durable ingress](docs/business-durable-ingress.md)
- [Business ingest contract](docs/business-ingest-contract.md)
- [Business relationships and documents](docs/business-relationships-and-documents.md)
- [Business schema workflow](docs/business-schema-workflow.md)
- [Command gateway](docs/command-gateway.md)
- [Concurrency](docs/concurrency.md)
- [Credential references](docs/credential-references.md)
- [Generic json snapshots](docs/generic-json-snapshots.md)
- [Json flows](docs/json-flows.md)
- [Mapping lifecycle](docs/mapping-lifecycle.md)
- [Native delivery recovery](docs/native-delivery-recovery.md)
- [Native http read](docs/native-http-read.md)
- [Native page delivery](docs/native-page-delivery.md)
- [Operations status](docs/operations-status.md)
- [Operations tui](docs/operations-tui.md)
- [Platform checks](docs/platform-checks.md)
- [Plugin process](docs/plugin-process.md)
- [Regulated wal](docs/regulated-wal.md)
- [Runtime settings](docs/runtime-settings.md)
- [Shared certificate preparation](docs/shared-certificate-preparation.md)
- [Tui appearance](docs/tui-appearance.md)
- [Windows](docs/windows.md)
- [Workspace demo](docs/workspace-demo.md)
- [Workspace shortcuts](docs/workspace-shortcuts.md)
- [Architecture decisions](docs/adr/README.md)
- [PLC4X bridge](connectors/java-plc4x/README.md)
- [Development workflow](tasks/README.md)
