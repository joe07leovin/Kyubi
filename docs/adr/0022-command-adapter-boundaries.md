# ADR 0022: Shared command application and isolated write adapters

> **Current reading (2026-11-08):** Shared coordinator and separate gateway/transport/native
> write adapters implemented for the simulator profile. Resource ownership, uncertain
> reconciliation and no blind retry remain mandatory; production distributed fencing is absent.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Shared coordinator, isolated adapters and loopback network execution implemented.
- **Date:** 2026-11-03

## Context

Two-way integration must not duplicate approval, audit or retry logic in each
protocol adapter. The read-only Source process must not acquire write capability
just because a gateway is installed. Protocol failures must remain local to their
driver, while uncertain audit durability must fail closed for new writes.

## Decision

Reuse `kyubi-wal` for both collected data and command audit. The read
collector owns its raw chain; the separate write gateway owns its write chain.
They share the same engine, canonical formats, recovery and read/verify tools,
not the same single-writer file chain. CommandCoordinator is application
orchestration over LogStore, not another storage engine.


- `kyubi-core::command` remains pure domain: bounded requests, review rules,
  typed audit, identities and evidence. It contains no device-write port.
- New `kyubi-command` is the shared application/ports boundary. Its only
  normal workspace dependency is core; its only other direct dependency is
  thiserror. No Tokio, MQTT/OPC UA library, concrete WAL, UI or HTTP dependency
  belongs in it. A generic `CommandCoordinator<L: LogStore>` centralizes persistence.
- `CommandCoordinator` stores requests once, reuses receipts for identical retries,
  refuses conflicting IDs, seals review once and validates the replayed lifecycle.
  Only gateway receive time may differ on an otherwise identical redelivery.
  Request identity never changes merely because the transport reconnects.
- Retained identities are bounded to a configured 1–10,000. At capacity, refuse
  new IDs; do not evict previous decisions and accidentally permit replay.
  Startup fails on over-capacity history. Archiving/retention is future work.
- Mark the journal stopped *before* awaiting an append. On a storage error,
  inconsistent append result or cancellation, no later mutation is accepted
  until reopening/reconciliation. Never issue a receipt before durable append.
- `WriteDriver` is a gateway-only port. It receives native target/value,
  correlation identity and a bounded timeout, not the WAL, policy, credentials
  of other drivers, approval UI or journal. `NativeWrite` is data, not an
  authorisation capability. Driver implementations own their native connection,
  address validation and a single native attempt; no automatic write retries.
- Return explicit Accepted(native status), Rejected(native status), Uncertain
  or definitely NotSent. Accepted is not read-back confirmation. A possibly
  dispatched timeout is Uncertain, not a safe retry instruction.
- Drivers use independent instances. The future execution composition root must
  use bounded per-device workers, common deadline/cancellation supervision and
  per-device error containment. It must not hold the journal/global-driver lock
  while awaiting network I/O or cancel all workers on one driver's failure.
- Existing read adapters, Kyubi Host publisher and `kyubi-bin` do not depend on
  the write application. A future opt-in gateway binary will compose the shared
  application with separate intake, storage and device adapters. Write adapters
  may depend on the application ports, never on another protocol adapter.

## Enforced boundaries and evidence

Architecture tests check the application dependency allowlist, absence of
runtime/protocol/concrete-adapter dependencies and absence of the write-port
application from the read process and existing adapter dependency closures.
This is a deliberate application-layer exception to the original core-only
adapter rule, not permission for adapter-to-adapter dependencies.

The same journal contract runs against InMemoryLogStore and real WAL. Tests
cover retry/reopen, changed-intent refusal, bounded identity capacity, invalid
history, duplicate review, approval flush failure and cancellation during append.
Fake drivers demonstrate substitution and independent outcomes on different
devices/protocols. These tests do not prove real network worker containment;
that requires the execution adapter/runtime milestone.

## Implemented execution composition (2026-11-03)

The shared `CommandCoordinator` now persists execution intent, per-target claims,
native outcomes and normal-source confirmation. It reconstructs claims on
restart, treats orphan attempts as Uncertain, refuses Busy and never dispatches
from recovered approval. `kyubi-command` still has normal dependencies on
core/thiserror only. Existing canonical records are unchanged; execution uses
ADR 0002 amendment 10.

`kyubi-gateway` is a second composition root, allowed anyhow. It owns bounded
MQTT intake, per-target workers and policy wiring. `kyubi-command-mqtt` owns
only MQTT5 transport. `kyubi-opcua-write` owns one bounded native attempt,
with its own session and no policy, WAL or MQTT dependencies. Read/write adapters
share `kyubi-opcua-common`, which depends only on native types/thiserror;
there is no duplicate namespace parser or Source-to-write dependency.

The audit mutex never spans native network I/O. Explicitly bounded workers
finish independently; storage failure blocks new authorization. Native success
remains AwaitingReadback, and timeout uncertainty retains ownership across
restart until newer matching normal-source evidence reconciles it. There is no
automatic retry, expiring lease, manual release or distributed fencing.

Application tests cover simultaneous target claims, independent targets,
real-WAL restart, duplicates, quality/sequence checks and release rules. A TCP
peer accepting without answering proves bounded native timeout. The executable
Docker rehearsal proves two real requester principals, one approval principal,
Busy, one attempt per intent, retained rejection, restoration and both verified
WALs. This is a loopback simulator profile; production security and power-loss
qualification are separate.

[Gateway guide](../command-gateway.md) · [Concurrency](../command-gateway.md)

## Boundary clarification (2026-11-08)

See [accepted ADR 0034](0034-audit-reader-and-sdk-boundaries.md).

ADR 0034 clarifies the common crate's two feature modes: address-only/default
contains native types, while explicit native-sdk shares protocol-specific SDK
settings/mechanisms with read and write adapters. Neither mode owns approval,
audit, retry or execution authorization. Gateway config receives verified audit
data through composition; configuration never opens the WAL adapter itself.

```mermaid
flowchart LR
    TYPES["Address-only common types"] --> READ["Read-only adapter"]
    TYPES --> WRITE["Isolated write adapter"]
    SDK["Explicit native-sdk protocol infrastructure"] --> READ
    SDK --> WRITE
    GATEWAY["Gateway policy / approval / audit"] --> WRITE
```

Arrows show supplied types/mechanisms or authorized dispatch; there is no
read-adapter-to-write-adapter dependency or transfer of approval authority.
