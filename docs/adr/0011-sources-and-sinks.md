# ADR 0011: Sources and Sinks, one package per system

> **Current reading (2026-11-08):** Terms implemented. Package matrix includes future protocols;
> only native OPC UA Source is currently registered for new connections. Separate gateway write
> adapters (0022) do not turn read Sources or Kokonoe into write paths. 0031/0033 refine
> infrastructure dependencies.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Accepted
- **Date:** 2026-10-30
- **Amends:** ADR 0001 (the `Connector` port is renamed `Source`)

## Context

The data-in port was called `Connector` (ADR 0001, 0007). The plan now has
systems that Kyubi both reads from and writes to:

- **MQTT:** readings come in from a broker (Sparkplug B, plain topics), and
  Kyubi Host (ADR 0006) sends readings out to a broker.
- **The cloud:** it imports edge logs (ADR 0004) and may forward them on.
- **Parquet:** files written from sealed segments (ADR 0010).

"Connector" does not say which way data flows, and an MQTT "connector"
would be two unrelated things in one name. Industrial integration tools
say **Source** (data in) and **Sink** (data out); the names say the
direction.

## Decision

### Terms

- **Source:** a port that brings data **into** the log. It only receives
  and hands over (ADR 0007); it never writes to the system it reads.
- **Sink:** a port that takes data **out of** the log, from sealed records
  only, and sends it to another system. It never writes into the log's
  sealed records, and never to a PLC or any plant system.

### Rename, no behaviour change

`Connector` becomes `Source`; with it `ConnectorEvent` → `SourceEvent`,
`ConnectorError` → `SourceError`, `FakeConnector` → `FakeSource`,
`OpcUaConnector` → `OpcUaSource`. Methods, events, errors and every
behaviour stay as they are; no hash or record changes.

Earlier ADRs keep their wording; where they say `Connector`, read
`Source`. The crate `kyubi-connectors` keeps its name until it is split
into packages per system (below).

### One package per system

Each external system gets **one package** (adapter crate). A package
implements a `Source`, a `Sink`, or both, as the system needs:

| Package | Source | Sink |
|---|---|---|
| OPC UA | yes | **never** |
| Modbus | yes | **never** |
| MQTT / Sparkplug B | yes (subscribe) | yes (Kyubi Host, ADR 0006) |
| Cloud | yes (import an edge's sealed log, ADR 0004) | yes (forward) |
| Parquet | no | yes (ADR 0010) |

- **OPC UA and Modbus are Source-only, forever.** These packages talk to
  PLCs; they never get a Sink, and no write path exists in them (ADR 0008
  enforces it for OPC UA). Writing to a plant system is not a Sink's job;
  it is a separate, gated design (ADR 0012).
- A package's Source and Sink share connection code for their system but
  are separate types behind separate ports.
- Packages depend on core only, as every adapter does (ADR 0001).

### The Sink port

The `Sink` trait is **defined with the first Sink that is built** (Kyubi Host, M6, or Parquet export, M6b), in core, from what that Sink needs.
Not before: a port designed without a user guesses. Expected shape: it
reads sealed records through `LogReplay` and keeps its own position.

## Consequences

- Names say the direction; a new system is one package with the parts it
  needs.
- The read-only rule stays structural: the packages that talk to PLCs
  have no outbound type at all.
- Code, rustdoc, README and the project working rules use Source; older ADRs say Connector.

## Alternatives considered

- **Keep `Connector`.** Ambiguous once data flows out as well.
- **One package per direction** (`kyubi-mqtt-in`, `kyubi-mqtt-out`).
  Duplicates connection and security code for the same system.
- **Define `Sink` now.** No Sink exists yet to shape it.

## Boundary clarification (2026-11-08)

See [accepted ADR 0034](0034-audit-reader-and-sdk-boundaries.md).

ADR 0034 keeps concrete WAL reading outside configuration and scopes native SDK
sharing to an explicit protocol-infrastructure feature. Address-only/default use
remains isolated. Source/Sink direction and command separation are unchanged.

```mermaid
flowchart LR
    SOURCE["Read-only Source"] --> WAL["Sealed observations"]
    WAL --> SINK["Publishing / export Sink"]
    REQUEST["Separately authorized command"] --> GATEWAY["Gateway application and isolated write adapter"]
```

Arrows show data/control flow; Source and Sink acquire no command authority.
