# CMMS integration: quick milestones

Date: 2026-11-04. Status: local durable business ingress/outbox implemented; real vendor connection pending.

[ADR 0029](adr/0029-business-connector-platform.md) supersedes the vendor-first
implementation order below. Shared configuration, HTTP infrastructure, plugin
runtime and durable ingress serve CMMS and REST-capable ERP integrations.
openMAINT is the first real plugin, not the framework. The original acceptance
cases below remain the real-CMMS demo target, not the order for building shared
mechanisms.

Priority update: the [integration roadmap](integration-roadmap.md) puts the
audited MQTT → OPC UA return path first, followed by audited live configuration.
The numbered CMMS steps below run after those milestones; they are not the
overall project execution order.

Goal: demonstrate a real work-order update flowing from openMAINT through a
Python connector into Kyubi's WAL and Kyubi Host, linked to existing PLC equipment.
Configuration changes must be auditable and eventually apply without restarting
`kyubi run`. CMMS takes priority over the proposed Modbus demo.

## Original real-CMMS demo acceptance cases

| Step | Deliverable | Done when |
|---|---|---|
| 1. Real CMMS and record contract | Set up an isolated, pinned openMAINT demo. Prove authenticated REST reads of an asset and work order. Decide the stored business-record schema and stable source identity. | P-201 and WO-1042 exist; changing the order's status yields an identifiable new source revision. Installation, API permissions, pagination and change-detection behavior are documented. |
| 2. Python connector → WAL | Build the smallest durable ingestion path and Python REST poller, using ADR 0005 as a proposal to reconcile with today's code. | Create/update records are sealed before acknowledgement; the poll cursor advances only after durable acceptance. Re-polling or retrying the same source revision does not append duplicates within the documented dedupe window. |
| 3. Equipment link → Kyubi Host | Review an explicit link between the CMMS asset ID and the existing P-201 equipment identity. Publish versioned business events over Kyubi Host's JSON face. | A consumer sees both the pump's PLC readings and linked work-order events. Open → Completed creates a new immutable event and preserves the earlier one. |
| 4. Audited configuration | Extend existing mapping history into a sealed audit of connector, collection and mapping activation. | The audit identifies actor, time, change ID, old/new digests and revision, then records validated/rejected and activated/failed outcomes. No activation occurs before its intent is durable. |
| 5. Live apply | Apply supported changes to affected components while `run` stays active. | Changing CMMS polling or a supported mapping does not restart the service or interrupt unrelated OPC UA collection. Old/new revision boundaries are explicit; invalid changes keep the old active revision. |
| 6. Repeatable demo and recovery proof | Add one guided rehearsal, observable checks and Windows/macOS/Linux instructions. | Create WO-1042, change its status, observe WAL + MQTT, apply a live change and inspect its audit. A separate recovery test restarts once and proves cursor/dedupe recovery. |

Each step is a small reviewable change with scoped checks. Do not build later
steps into an earlier step merely to make the demo appear complete.

## Intended flow

```text
openMAINT UI → REST API → Python poller → durable ingestion → WAL → Kyubi Host → MQTT
                                                        │
                                       reviewed link to equipment P-201

TUI / CLI apply → sealed change intent → validate and switch affected components
                                        → sealed outcome + activation boundary
```

## Decisions to settle in step 1

- Preserve source system, entity type, entity ID, source revision, source update
  time and received time. A business event must not pretend to be a numeric
  sensor reading. Inspect the existing JSON payload and record types before
  deciding whether a new record kind is necessary.
- Source revision identity must be stable across retries. Prefer a source
  change/version ID; if unavailable, define deterministic content hashing and
  timestamp handling explicitly. Same identity with different content is a
  conflict, not an overwrite. Snapshot polling cannot recover intermediate
  changes the CMMS does not expose; do not claim complete source event history.
- Define bounded pagination, timeouts, rate-limit retries, outage behavior,
  buffering and deduplication retention. Do not promise exactly-once delivery
  outside that retention window. A polling outage must be observable.
- Bind a CMMS asset to equipment through reviewed external IDs. Names alone do
  not establish identity; an unlinked record stays explicitly unlinked.
- Use the JSON publication path for work orders. Define a versioned payload,
  event ID, equipment reference and WAL RecordRef; do not assume arbitrary
  business objects fit the existing Sparkplug metrics or topic implementation.
- Decide whether configuration events share a WAL or use a dedicated audit log
  linked by change IDs. Use the canonical sealing path, never an unaudited text
  file. If canonical record encoding changes, amend ADR 0002 and regenerate
  known-answer fixtures once.

## Live configuration and audit acceptance

- Draft edits are distinct from applied revisions. Keep existing mapping audit
  history and approval categories; make the activation audit reference them.
- Persist change intent before any runtime switch. Specify what the digest
  covers and retain a redacted diff or snapshot sufficient for reconstruction;
  never put API tokens or passwords into audit payloads.
- Associate each event with the revision actually used. For an independent
  audit log, include an unambiguous raw-log boundary/reference; a timestamp
  alone does not establish ordering across logs.
- Plan and validate before switching. Drain affected work under its old
  revision; activate the new revision at a defined boundary. Reject unsupported
  live changes with a clear restart-required message rather than silently
  restarting or partially applying them.
- Reconcile pending activation intent after a crash. If the runtime switch
  happens before its outcome is sealed, recovery must report and reconcile the
  uncertainty; it must not invent an activation or success record.
- A final failure must be sealed when the audit WAL is writable. Audit failure
  blocks new activation; a failed final audit write must surface as a fault.

## Scope and visible limits

- Start with read-only CMMS ingestion. Creating work orders from Kyubi or
  writing PLC setpoints is the separate, higher-priority gateway milestone
  described in the integration roadmap (ADR 0012).
- Step 2 establishes the shared ingestion boundary so Python is an actual
  supported extension, not a simulated OPC UA server hiding a missing adapter.
  The front door in ADR 0005 is proposed, not already implemented.
- Steps 1–4 may still require a documented service restart for configuration
  changes. Normal work-order updates never require a manual restart. Step 5
  removes restart requirements only for its explicitly supported changes.
- Modbus and model-assisted work remain deferred. No real plant writes, extra
  UI redesign or automatic ontology-rule changes are part of this roadmap.
- Windows native CI has passed. Abrupt power-loss qualification on Windows
  NTFS remains a separate production-readiness track (ADR 0021); process-crash
  tests do not replace that qualification.
- Keep demo configuration, CMMS state, credentials and WAL outside the project
  checkout. Do not run ignored chaos/soak tests automatically.

## References

- [openMAINT](https://www.openmaint.org/en/) and [official download/setup requirements](https://www.openmaint.org/en/download/latest-version).
- [ADR 0005: proposed Python ingestion boundary](adr/0005-front-door-and-python-sidecar.md).
- [ADR 0009: mapping](adr/0009-isa95-isa88-mapping.md).
- [ADR 0012: separate write gateway](adr/0012-write-back-gateway.md).
- [ADR 0021: Windows storage limits](adr/0021-native-windows-storage.md).

## Current implementation order

1. Business observation/plugin contract and two incompatible conformance fixtures.
2. Shared Python HTTP and connector-runtime SDK.
3. Rust durable ingress, outbox/checkpoint and restart/concurrency proof.
4. Prepare openMAINT adapter; qualify it against the actual server/API (live gate pending).
5. Business connections/resources in unified TUI, reviewed asset links and Kyubi Host JSON.
6. Audited business actions and normal-read confirmation for CMMS, then CRM/ERP adapters.
7. Audited live profiles and repeatable cross-platform demo.

Scope boundaries and detailed acceptance gates are in ADR 0029. No local Docker
installation is required to begin the shared contract/fixture work.

## Implementation evidence (2026-11-04)

Gate 1: business contract implemented in core and `kyubi-ingest-json`; Python
reference producer and shared known-answer fixtures prove language independence.
See [wire contract](business-ingest-contract.md). No listener, CMMS poller or durable
ingress is enabled yet. Gate 2 read infrastructure is described below; durable delivery is next.

Gate 2 foundation: shared versioned profiles, secret references, HTTP read limits
and page traversal tested against offset-CMMS and cursor-business fixture APIs.
No real vendor integration or persistent polling daemon is claimed. Gate 3 must
add durable outbox/checkpoint, ownership and Rust WAL ingress before any cursor
can be committed or an ingestion acknowledgement advertised.

Gate 3: [durable ingress/outbox](business-durable-ingress.md) now connects the
shared page runtime to the existing sole raw WAL writer, with sync-before-ACK,
original duplicate receipts after restart, conflict/capacity refusal, atomic
page checkpoints and local concurrent-owner protection. Real-CMMS access is next;
fixtures and synthetic work orders are not presented as actual openMAINT proof.


## openMAINT preparation and agreed direction

The user selected openMAINT; no real instance is available yet. The independently
packaged `connectors/python-openmaint` candidate targets the documented CMDBuild
4.0 REST v3 card contract. Fixture tests are preparation only, not completion of
the real-vendor gate. Provision/verify the actual version/API and resource model
before using it. See its README for exact limits and the handover checklist.

[ADR 0030](adr/0030-business-workspace-and-actions.md) records the unified
Configure/Operate/Inspect business views, separately authorized audited outbound
actions, and the deferred configurable hierarchy/fleet direction. Raw F3 evidence
exists; a full CMMS resource workspace and outbound vendor actions do not yet.


The local openMAINT 2.4.2 / CMDBuild 4.2.0 demo subsequently verified REST v3
CorrectiveMaint workflow collection. Two polls produced three unique WAL
observations, including CM.000.000.003 in Execution. The changed-revision check
and read-only account qualification remain pending.
