# Kyubi

Kyubi collects data from PLCs and business systems, seals readings in a local
tamper-evident log, and publishes sealed data through MQTT and Sparkplug B.
Context connects readings with assets, meaning, documents and tickets. Approved
writes use a separate execution path and independent readback; uncertain writes
are never automatically retried. The write gateway is currently simulator-qualified.

Source adapters own protocol/vendor behavior. Installed packages can run through
language-neutral process contracts; PLC4X/Modbus collection is proven. Environment
credential references keep secret values out of saved configuration. Business
native reads and approved business actions remain in progress.

[Install](docs/install.md) · [Get started](docs/getting-started.md)

## Architecture

Today:

```mermaid
flowchart LR
    PLC[PLCs / systems] --> AD[Adapters] --> WAL[(Sealed local log)] --> KO[Kokonoe] --> MQ[MQTT / Sparkplug]
    GW[Write gateway — simulator only]
```

Planned ([ADR 0040](docs/adr/0040-rules-ask-signing-web.md), order in [WANT.md](WANT.md)):
a rules engine reads sealed values and seals its results back into the log (at the
plant by default, in the cloud only for cloud-only rules); write rules go through the
command gateway with two signers; Ask, a separate Python service, only proposes into
Approvals; Ed25519 signing and roles; a verified cloud replica and Nexo; a web app
built to the owner's design.

## Main commands

- `kyubi run` — collect configured sources into the sealed log.
- `kyubi read` — inspect recorded values and gaps.
- `kyubi verify` — verify the log's integrity.
- `kyubi status` — inspect observed runtime status.
- `kyubi open` — open the retained local operator interface.
- `kyubi adapters` — review, install and list adapter packages.
- `kyubi connections` — configure, review and test installed-source connections.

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
