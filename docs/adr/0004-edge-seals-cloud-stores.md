# ADR 0004: Edge seals, cloud stores

> **Current reading (2026-11-08):** Sealing/import engine and fork rejection exist. Outbound
> fleet transport, Nexo registration/authentication, residency and recovery are planned.
> Original two-log/no-listener topology is refined by mapping/write log kinds and local business
> ingress.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Accepted (end of M1, 2026-10-29)
- **Date:** 2026-10-29
- **Amends:** ADR 0001 (ports), ADR 0002 (genesis), ADR 0003 (WAL modes)
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

Most customers run in the cloud. Plant networks allow outbound connections
only, links to the cloud drop, and readings must never be lost or silently
altered on the way. The guarantees so far (store first, append only,
tamper-evident chain) were designed for a single process that reads, stores
and serves. They must now hold across two sites connected by an unreliable
network.

## Decision

### Topology

| | Kyubi Edge (on site) | Kyubi Cloud |
|---|---|---|
| Runs | Connectors; sealing into the hash chain; store-and-forward buffer | Verification; storage; checks; read-only API |
| Network | Outbound only, mTLS. No listening ports | Accepts edge connections; serves the API |
| Writes to a PLC | Never | Never |

### Each edge owns its chain

- **Sealing happens at the edge**, as close to the source as possible. From
  the moment a reading is stored at the edge, any change to it is detectable,
  including changes made in transit or in the cloud.
- **One log per edge.** Each edge has a `LogId`. The cloud keeps one log per
  `LogId` and never merges edges into one chain: edges are independent, can be
  offline for days, and must not be able to affect each other's ordering.
- **Log identity is structured:** `LogId { edge: EdgeId, kind: LogKind }`, with
  `LogKind` Raw (1) or Derived (2), displayed as `<edge>/raw` and
  `<edge>/derived`. Each edge has exactly one raw and one derived log.
- **`EdgeId` format:** lowercase `[a-z0-9-]`, 1–64 characters, no leading or
  trailing `-`, no reserved suffixes. Convention: `site-area-edgeNN`, for
  example `pbg-salts-edge01`. The format is enforced; the convention is
  documented.
- **The cloud never seals into an edge's log.** It can only import envelopes
  the edge sealed.
- **Genesis is bound to the log.** The first envelope's `prev_hash` is
  `sha256(len-prefixed "\x73elvedge.genesis.v1" ‖ LogId)` instead of 32 zero
  bytes (ADR 0002, amendment 1). An edge's chain cannot then be imported as another edge's log, or
  spliced into it. This amends ADR 0002; it is made now, while no production
  data exists, and the known-answer values are regenerated once.
- **A chain is never restarted.** A reinstalled or replaced edge gets a new
  `EdgeId`.

### Two WAL modes behind two ports

The WAL is one storage engine used in two modes, chosen when a log is created,
recorded in the log's manifest, and enforced as a typestate:

| Mode | Used by | Port | Who chains |
|---|---|---|---|
| **Sealing** | Edge raw log; cloud derived logs | `LogStore::append(records)` | The store, as before |
| **Import** | Cloud copy of each edge log | `LogImport::import(envelopes)` | The edge; the store only verifies |

Reopening a log in the other mode fails. A cloud import log cannot seal, and
an edge log cannot import.

The ports change as follows (ADR 0001 lists four; with `AlarmSink` below, there are now seven):

- **`LogReplay`** (new supertrait): `replay(from)` and `head()`. This is the read
  side both modes share. Forwarders and check runners depend only on it.
- **`LogStore: LogReplay`**: `append(records)`. Unchanged behaviour: all or
  nothing, empty batch is a no-op.
- **`LogImport: LogReplay`** (new): `import(envelopes) -> ImportReceipt`.
- **`AlarmSink`** (new): `raise(alarm)`, below.
- `LogReplay` also reports which `LogId` a store holds.
- `Connector`, `Check` and `RowReader` are unchanged.

### Import rules

`import` takes envelopes that were decoded from the wire with
`Envelope::decode` (so each one's hash is already verified) and:

1. **Chains them** onto the log's current head with `verify_from`, or from the
   log's bound genesis for an empty log. A gap, a broken link, or a foreign
   genesis rejects the whole batch.
2. **Is idempotent for re-sends.** Store-and-forward delivers at least once.
   Envelopes at or below the head are accepted as already present only if each
   one's hash equals the stored hash at that id; the rest of the batch is then
   imported.
3. **Rejects forks.** An envelope at an existing id with a different hash is a
   fork: the batch is rejected, nothing is stored, the error names the log, the
   id and both hashes, the store logs it at error level, and it raises an
   **alarm** (below). This is a security event.
4. **Is all or nothing**, synced before returning, like `append`.

`ImportReceipt` reports how many envelopes were imported, how many were
already present, and the new head (id and hash). It is returned only after
that head is recorded durably in `ACKED` (ADR 0003, "Import mode"), so a
head the edge acts on, for example to delete segments under retention, is
never one the cloud could lose on restart. The rules are implemented
once, as the pure function `plan_import` in core, which every `LogImport`
implementation calls. The edge resumes forwarding from the
cloud's head for its log.

### Records the cloud produces

Checks run in the cloud, and operators correct data there. Those records
(`CheckResult`, `Tombstone`) are sealed by the cloud into the edge's
**derived log** (`<edge>/derived`), in sealing mode. The edge's chain stays exactly as the edge
sealed it.

- A record's `subject` is a `RecordRef { log: LogId, seq: SeqId }`, not a bare
  `SeqId`, so a reference is unambiguous across logs. A check result points
  into the edge's raw log; a tombstone can point into either log, including
  at a wrong check result in the derived log.
- This changes the canonical encoding of `CheckResult` and `Tombstone`. It is
  made in the same pass as the genesis change, so encoding v1 changes once.
`DataGap` records for channel silence are produced at the edge, where silence
is observed; an edge that stops reporting is a cloud monitoring alarm, not a
record.

### Alarms

Conditions that need a human are raised through an `AlarmSink` port. Adapters
raise alarms; the composition root decides where they go (logs first, then the
API's health endpoint and notification channels).

- **`raise()` never blocks and never fails the caller.** Alarms go through a
  bounded hand-off to whatever delivers them. When it is full, the alarm is
  dropped and a dropped-alarm counter is incremented; the counter is itself
  reported.
- **Every alarm carries** its `LogId`, where it happened (a `RecordRef`, or a
  segment and byte offset for damage below the record level), and a timestamp.
- **Severity per case:**

| Alarm | Severity |
|---|---|
| `Fork` | critical |
| `ChainBroken` | critical |
| `Corruption` | critical |
| `TornTailQuarantined` | warning |

- **Repeats are collapsed.** The same alarm at the same place within a short
  window (configurable) is delivered once, with a count of repeats.
- **Split between core and adapter.** Core holds `Alarm`, the severities, the
  `AlarmSink` port, and the collapse logic (`Collapser`), which is pure: it
  takes the current time as an argument. The bounded hand-off, the
  dropped-alarm counter and the real clock are an adapter, built in M4.

### Edge retention

The edge's log is a store-and-forward buffer and cannot grow forever. "Append
only, never deleted" applies to the authoritative copy, which is the cloud's
import log for that edge.

- With each import, the cloud returns an **acknowledgement carrying its head's
  id and hash** for that log.
- The edge deletes data **only if both match** its own envelope at that id. A
  mismatch means the cloud holds something the edge did not seal: the edge
  deletes nothing and raises an alarm.
- The edge deletes whole **sealed segments** whose last id is at or below the
  acknowledged id, never part of a segment and never the open segment.
- Before deleting, the edge records the acknowledged head in a synced marker
  file. On recovery, the oldest remaining segment's header (first id and the
  `prev_hash` it links to) must agree with the chain the marker attests, and
  the chain is verified from there instead of from genesis. Missing segments
  without a marker that covers them stop the open, as before.

Retention is built with the forwarder, in M7.

### Transport and identity (M7)

The edge forwarder and the transport are built in M7, edge-to-cloud forwarding. When they are:

- The edge connects out over mTLS. The client certificate identifies the edge,
  and the cloud accepts imports only into the log whose `LogId` matches that
  identity.
- The edge reads its own log through `LogReplay` and sends batches of storage
  bytes (ADR 0003). The cloud decodes, imports, and returns the receipt.

### API

The read-only API runs in the cloud and serves each log separately
(`/logs/{log_id}/rows?since=&limit=`), returning that log's head with every
response (ADR 0002). `RowReader` stays per-log; the cloud's composition root
maps `LogId` to readers.

### Cloud storage

In v1 the cloud uses the same file WAL, one directory per log, on a persistent
volume. Object storage, if needed, is a later adapter behind `LogImport` and
`LogReplay`.

### Before the transport exists

M4 runs edge sealing and the API in one process. An M4 test copies the edge
log into a second, import-mode log through `LogImport`, and checks that both
logs have the same head and that the API serves the same rows from either.
That verifies the cloud path without a network.

## Consequences

- Tamper evidence starts at the plant, not at the cloud boundary.
- A network outage costs latency, not data: the edge buffers and resumes from
  the cloud's head.
- The cloud can prove that each edge log is complete and unforked, and that no
  edge's data was attributed to another.
- One storage engine serves both sites; the mode is fixed per log, so a
  misconfigured deployment fails at open rather than silently forking.
- Three more ports (`LogReplay`, `LogImport`, `AlarmSink`), and an extra
  derived log per edge in the cloud.
- The known-answer values from ADR 0002 change once, because genesis changes.

## Alternatives considered

- **Cloud seals what the edge sends.** Simpler edge, but anything that changes
  data before the cloud (edge disk, network, ingest) would be undetectable.
- **One merged chain in the cloud.** One order across edges creates
  contention, lets a stalled edge block others, and mixes tenants in one
  chain.
- **Cloud pulls from the edge.** Requires inbound connections to the plant
  network, which customers do not allow.
- **One `LogStore` with an `import` method.** An edge store would have to
  implement an operation it must never perform; separate ports make the wrong
  mode unrepresentable.
