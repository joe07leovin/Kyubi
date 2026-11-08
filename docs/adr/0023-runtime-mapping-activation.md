# ADR 0023: Stored revisions and runtime activation are different events

> **Current reading (2026-11-08):** Stored desired revision differs from active runtime.
> Mapping-only original scope is extended by 0024 source handover; not all settings hot-
> activate. Settings policies in 0033 require restart.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Implemented; extended by ADR 0024 for source handover.
- **Date:** 2026-11-03

## Extension (2026-11-03)

The original mapping-only scope below is historical. [ADR 0024](0024-source-handover.md)
adds per-device live collection/connection replacement, readiness, rollback and
source origin/epoch binding. Fixed edge/state/standards/backfill settings still
require restart. Runtime outcomes now also include Failed and Restored.

## Context

An engineer can store a reviewed bundle while `run` still uses its startup
mapping. Mapping history proves who stored it; it does not prove when a running
collector selected it. Restarting collection for every naming change creates
unnecessary gaps. Future operations screens also need truthful active/desired
state rather than equating a file with runtime success.

## Decision

The composition root polls small input metadata once per second; complete
candidates are read/hashed only when their bundle or file metadata changes. It uses
the existing import CAS lock, skips in-flight commits, pins a complete candidate,
checks the sealed import digest against the actual bundle, and validates it
through the existing schema/mapping and Kyubi Host builders. It hashes
config bytes, mapping, rules, collection overlay and bundle identity with framed
optional fields. Native adapter rules remain in their adapters; core gains only
a protocol-neutral RuntimeConfig record and validation.

For this step, only mapping/rule changes with identical external config and
collection bytes can activate live. A changed connection, credentials reference,
collection list, sample interval, edge or log path is refused for live activation;
the old runtime continues and the decision says restart required. This deliberate
boundary precedes a separate per-device collection/connection handover. It is
not full hot configuration support.

Runtime decisions are sealed in the existing raw WAL, not a second JSON audit:
Started, Prepared, Activated and Rejected. The record names the runtime actor,
old/candidate digest, bundle and sealed mapping import RecordRef where available.
Following that import shows the engineer and approvals. The runtime actor is
`run`, not a fabricated end-user login. Legacy files without import provenance
remain explicitly unlinked. An unreadable candidate records a zero digest as
**unknown**, once per unreadable episode; it never fabricates a valid snapshot.

A bounded control queue hands audit requests to the sole raw writer. It flushes
any batch already pending, seals the marker, then acknowledges its actual raw
RecordRef. No activation proceeds on an unacknowledged audit. Invalid candidates
keep the old publication tasks. On an accepted candidate, Prepared precedes
bounded publication drain/offline, Activated is sealed, then new faces start.
The unchanged Source tasks continue receiving and sealing throughout. Retained
rename clears, births, persisted positions and mapping versions reuse the
existing Kyubi Host implementation. Accepted runtime selection is not broker PUBACK;
a disconnected broker still has its own delivery/backlog state.

Publication may replay old readings under the new map and normal births include
last values. The activation marker is a runtime selection boundary, not a claim
that every earlier raw record always publishes under its old mapping. Each
publication carries its map version. Raw source identity/bytes remain unchanged.
Readers displaying today's names must distinguish that overlay from history.

`runtime-status.json` is an atomic **last-decision cache**, updated after sealing.
It carries active/candidate digests, import and raw refs. Prepared keeps the old
active digest. It is not a heartbeat, proof that the process is running, or an
alternative to the raw audit. A cache-write failure warns without blocking ingest;
audit failure stops selection and cancels the collector through existing shutdown.
Shutdown closes raw first, then finishes Kyubi Host; the supervisor cannot orphan its
publication tasks. Replay after crash starts from the stored, validated startup
snapshot and appends Started; it never treats Prepared as broker success.

## Consequences and evidence

- Mapping edits need no Source reconnect or collector restart. Invalid live
  changes preserve the active mapping. Unsupported collection/connection edits
  are visible, not silently activated.
- One existing WAL writer, batcher, hashing implementation and publication stack
  remain authoritative. Core has no I/O, async runtime or protocol dependency.
- Startup retains the existing legacy mapping fallback behavior and warnings;
  Started records what was selected. Live candidates use strict validation.
- Tests cover mapping acceptance, invalid mapping, an incomplete import, rejected
  connection changes and acknowledgement only after a real WAL append/reopen.
  The isolated Python/MQTT rehearsal proves two live mappings, rename cleanup,
  import-linked raw boundaries, continued telemetry after rejection, exactly one
  normal shutdown gap and a verified WAL, with the same collector process.
- Source subscription/connection hot handover, full operations metrics/TUI,
  audited rollout failure after native reconnect and distributed coordination
  are separate milestones. See [operations UI](../operations-tui.md).

External secret-file contents and environment values are not watched by this
step. The snapshot binds configuration references; credential rollout remains
part of the explicit connector/publication configuration work, not an implied
audited secret-rotation capability.
