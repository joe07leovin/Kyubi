# ADR 0034: Audit-reader injection and feature-scoped OPC UA infrastructure

Status: Accepted — Joe Leovin approved design r2 and this decision with "ok approved", 2026-11-08.
Story/design: [007 r2](../designs/2026-11-08-007-inspection-settings.md).
Amends: [0001](0001-hexagonal-architecture.md), [0011](0011-sources-and-sinks.md)
and [0022](0022-command-adapter-boundaries.md) only as described below; no existing
format, authorization or core-purity contract is weakened.

## Context and evidence

At main 55e338d, config depends on WAL for acknowledged mapping audit lookup;
common's native-sdk feature declares optional core/client policy dependencies.
architecture.rs still requires config core+fs only and common to have no workspace
dependency at all. Both failures predate the inspection settings edits. Code and
acceptance gates must agree without quietly broadening peer-adapter access.

## Decision

Keep configuration independent of the concrete WAL adapter. Place acknowledged
audit-tail reading in kyubi-wal, reusing its verified reader. Composition supplies
the existing core audit data to configuration verification. No second parser,
configuration store or runtime activation authority is introduced. Callers must
preserve exact chain identity, provenance and capture failure behavior.

The address-only/default feature of common stays a types-only leaf. Its explicit
native-sdk feature may share existing protocol SDK policy with read/write adapters
and depend on core plus its already declared SDK/serialization libraries. This
feature is protocol infrastructure, not a domain/application/write authorization
layer. It cannot depend on WAL, configuration, command application, gateway, MQTT
or TUI. Tests must check both isolated default and native-sdk modes; workspace
feature unification is not evidence that default address use gained a client.

```mermaid
flowchart LR
    READER["WAL acknowledged reader"] --> PROOF["Core audit data"]
    PROOF --> COMPOSE["Bin / gateway wiring"]
    COMPOSE --> VERIFY["Config bundle / provenance verification"]
    COMMON["Common address types: default leaf"] --> NATIVE["Optional native-sdk protocol policy"]
    NATIVE --> ADAPTERS["Native read / write adapters; policy enforced by host"]
```

Arrows show data/wiring and feature extension, not permission to perform writes.
Read and write adapters remain separately composed. Stored bytes, WAL ownership,
review/expiry/approval, uncertain outcomes and independent readback remain intact.

## Alternatives and consequences

- Merely allow config->WAL in the test: rejected; preserves the peer dependency.
- Duplicate an audit parser: rejected; bypasses shared integrity/recovery behavior.
- Split SDK policy into another crate immediately: not proposed; feature isolation
  already supplies the actual variation. A future split needs demonstrated need.
- Delete architecture assertions: rejected; retain exact meaningful guards.

Joe Leovin approved this decision and design 007 r2 on 2026-11-08.
Implementation and focused verification evidence are recorded in that story/design;
acceptance does not waive compatibility, read-only or write-authorization gates.
