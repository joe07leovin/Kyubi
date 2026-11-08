# ADR 0001: Hexagonal architecture (ports and adapters)

> **Current reading (2026-11-08):** Core remains runtime/I/O-neutral. Read with 0011, 0021,
> 0022, 0031 and 0033: two composition roots and explicit leaf/security/config dependencies
> refine the original rule.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Accepted
- **Date:** 2026-10-29
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.
- **Amended by:** ADR 0011 (2026-10-30), the `Connector` port is now `Source`; data out goes through `Sink`s.

## Context

Kyubi Lite reads plant data over several protocols (OPC UA first; Modbus and
MQTT/Sparkplug later; EtherCAT and historians after v1). Its core guarantees
(store first, append only, a tamper-evident hash chain, read only) must be
testable without PLCs, brokers or disk.

The first README draft put the `Connector` trait in `kyubi-connectors` and
used tokio's `Sender` in its signature. That ties the domain to one async
runtime and makes adapter crates depend on each other to share the trait.

## Decision

- **`kyubi-core` is the domain.** It holds the domain types and four ports:
  `Connector` (data in), `LogStore` (append and replay), `Check` (validate a
  record) and `RowReader` (data out). It performs no I/O and depends on no
  async runtime or protocol crate.
- **Ports are runtime-neutral and object-safe.** Streams are
  `futures_core::Stream` behind a `BoxStream` alias; async methods use
  `async_trait`. A connector's stream is pulled, which gives back-pressure
  without naming a channel type.
- **Adapters implement ports and depend only on core.** `kyubi-wal`
  implements `LogStore` and `RowReader`, `kyubi-connectors` implements
  `Connector`, `kyubi-checks` implements `Check`, and `kyubi-api` consumes
  `RowReader`. No adapter crate depends on another.
- **`kyubi-bin` is the only composition root.** It builds the concrete
  adapters, injects them, and connects the stages with bounded tokio channels.
  Only it may use `anyhow`.
- **Fakes and contracts live in core** behind the `test-support` feature:
  `FakeConnector`, `InMemoryLogStore`, and `log_store_contract`, which every
  `LogStore` implementation must pass, including all-or-nothing appends under
  an injected storage failure.
- **The rule is enforced by a test.** `kyubi-bin/tests/architecture.rs`
  reads `cargo metadata` and fails if an adapter depends on another workspace
  crate, if core transitively pulls in a runtime, I/O or protocol crate, or if
  any crate other than `kyubi-bin` depends on `anyhow`. Only normal
  dependencies count; dev-dependencies (tokio in tests) are allowed.

## Consequences

- A new protocol or check is a new implementation of an existing port, with no
  edits to existing adapters.
- Domain logic and the hash chain are tested with in-memory fakes; one contract
  suite validates every `LogStore`.
- The runtime or the WAL backend can change without touching core.
- More crates and indirection than a single crate. Object-safe async traits
  cost one boxed future per call, which is negligible at plant data rates.
- Port signatures are a stable boundary: changing one touches every adapter and
  needs a new ADR.

## Alternatives considered

- **One crate with modules.** Simplest, but nothing enforces the boundaries.
- **Layered, with the WAL inside core.** Core would need I/O, and testing the
  domain would need a disk.
- **Traits defined in their adapter crates** (the README draft). Adapter crates
  would end up depending on each other, and core would leak tokio types.

## Platform utility amendment (2026-11-03)

ADR 0021 adds kyubi-fs, a leaf utility with no domain, runtime or workspace
dependencies. WAL and MQTT may depend on it for OS-specific publication; bin
also uses it for mapping revisions. It is not a port adapter and cannot depend
on other adapters. The architecture test enumerates these exact exceptions;
core and all other adapter dependency restrictions remain in force.

## Command application amendment (2026-11-03)

ADR 0022 adds a protocol/runtime-neutral kyubi-command application layer.
It depends on core, owns the gateway-only WriteDriver port and shares request/
review journalling through LogStore. It does not implement a concrete protocol
or storage adapter. Existing read adapters and the read binary cannot depend on
it. Future write adapters may depend on its ports without depending on peer
adapters; they are composed only in the separate gateway process. Architecture
tests enforce the exact current dependency allowlists.

## Boundary clarification (2026-11-08)

See [accepted ADR 0034](0034-audit-reader-and-sdk-boundaries.md).

The configuration adapter again depends only on core and leaf filesystem utilities.
Verified audit reading belongs to WAL; composition injects that evidence. Explicit
native-sdk protocol infrastructure is feature-scoped, with isolated address-only
and exact dependency guards. Core remains runtime/protocol/I/O-neutral.

```mermaid
flowchart LR
    ROOT["Bin / gateway composition"] --> CONFIG["Configuration adapter"]
    ROOT --> WAL["WAL audit reader"]
    CONFIG --> CORE["Core contracts"]
    CONFIG --> FS["Leaf filesystem utility"]
    WAL --> CORE
    WAL --> FS
```

Arrows are normal dependency/wiring direction; config does not depend on WAL.
