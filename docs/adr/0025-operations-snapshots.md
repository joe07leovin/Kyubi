# ADR 0025: Operational snapshots are bounded observations, not audit records

> **Current reading (2026-11-08):** Measured read-only cache/status contract implemented. Next-
> UI notes are historical: Operate/Inspect now exist under 0026–0028. Freshness is evidence age,
> not authorization, readiness or process liveness.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Snapshot contract, measured observations and CLI implemented. Operate added by ADR 0026; WAL Inspect added by ADR 0028.
- **Date:** 2026-11-03

## Context

The next TUI needs measured state, not invented sparklines or an old file labelled
live. Source value changes cannot establish session health: a static signal may
be healthy. Storage growth is not network bandwidth. Stored desired configuration
is not active runtime selection. Instrumentation must not create a second audit
engine, block ingestion, or grant any device write capability.

## Decision

`kyubi-core::operations` defines read-only Snapshot/StatusRead, lifecycle and
freshness types and optional small LinkObserver/PublishObserver ports. No runtime,
filesystem, JSON, MQTT or OPC UA dependency enters core. The native adapters report
session and acknowledgement events; they know no CLI, state directory or TUI.
The composition root owns counters, a bounded observation registry and JSON I/O.

`kyubi status` and `kyubi status --json` read `<state>/operations.json` through
the StatusRead adapter. Normal workspace context and `--config`/`--state` apply.
JSON schema version 1 uses explicit units in keys; timestamps are local epoch
milliseconds and measured durations use integer microseconds. Unsupported versions,
invalid identifiers/numbers and oversized input are refused. No unavailable
measurement is replaced with zero. The renderer/CLI must retain that distinction.

A dedicated sampler thread runs roughly once per second, outside the async ingest
pipeline. It observes atomics/short bounded locks, the existing raw reader, the
existing per-face position format and the runtime decision index. It writes an
expendable cache by temporary file + atomic platform rename, without a heartbeat
fsync. Cache failure warns once per failing episode; collection/audit continue.
Its final process phase is best effort: stopping never joins a blocked sampler.
After process exit an old Running sample is explicitly stale, not proof of life.
Successful publication, command permission and audit durability never depend on
this cache. No per-second metrics records are appended to the WAL.

### Measurements and limits

- Global sealed values, declared payload bytes and gap records count successful
  appends in this process; values include live and backfill. Append duration is
  monotonic wall time around the actual append path (including preparation and
  sync), with last/worst durations and failed-attempt count. It is not isolated
  fsync latency or network latency. No p95 is inferred from the maximum.
- Rates use successive counter deltas over the actual monotonic sample interval.
  First sample, zero window or counter reset yields unavailable. Process instance
  is its first available raw sequence; source epoch is its sealed opening sequence.
  Counters reset per process/worker, and consumers must reset trends on those IDs.
- Per-source delivered values/payload bytes count readings pulled from Source,
  before they enter the sealing queue. Last receive time is local, independently
  of original device timestamps. Source health is reported from real session,
  publish-response, keep-alive, disconnect and terminal-failure events; idle values
  do not downgrade a healthy session. Health is timestamped last evidence, not a
  new reachability probe or proof every selected channel subscribed successfully.
- Each MQTT face reports last connected broker (host/port/TLS only), link evidence,
  last correlated publish-to-PUBACK duration and its observation time. Timing starts
  before client submission, includes local queueing and reconnect/retry time, and
  ends at its actual PUBACK. It is not pure network RTT. At most 8192 in-flight
  timing samples are retained; excess timings are omitted, never fabricated.
  Link loss clears the last acknowledgement sample; timing state clears on a
  fresh broker session/disconnect. Out-of-order PUBACKs use existing token/packet
  correlation. Dropping a transport aborts its driver so it cannot orphan tasks.
- A face's persisted contiguous position is decoded using the existing canonical
  KokonoePosition implementation. Raw head minus position is **raw records**, not MQTT
  message count or seconds. Missing/corrupt/foreign/oversized positions are unknown,
  not zero backlog. Head and position are sampled independently; incomparable
  positions yield unknown. This is persisted progress, not every in-memory PUBACK.
- Last runtime selection follows the bounded `runtime-status.json` index to the
  actual raw RuntimeConfig envelope. The candidate/outcome/reason/import and active
  digest come from that sealed record. It does not badge the full chain Verified.
  Missing/stale/unreadable indexes remain unavailable; `read`/`verify` are still the
  audit tools. The operational snapshot itself is not authenticated audit evidence.

Bounds: 256 sources, two publication faces, 256 KiB status cache, 4 KiB position
input, 8 KiB runtime index and one indexed decision envelope per sample. No payload
history or unbounded trend array is copied into the cache. Counts are individually
atomic observations; the entire snapshot is not a transaction across devices,
writer and brokers. Each link/PUBACK has its own time. Under slow sampling the
cache ages rather than stalling collection. A monotonically assigned face generation
prevents retired publishers' late events from replacing their successors' metrics;
validation-only transport builds cannot displace actual runtime observations.

Freshness is computed by the reader, not frozen in the cache. More than five
seconds old means Stale; future capture time means ClockSkew. Even Fresh means
recently sampled evidence, not PID verification. Clean/failed process phase writes
can be absent when the process exits quickly or is killed; freshness handles this.
At stop the cache may retain the last active worker list. It must never be used as
an authorization, readiness or service-health probe.

## Evidence and next gates

Tests cover rate/reset semantics, missing/oversized/future-schema caches,
round-trip/freshness/clock skew, missing/corrupt positions, absent acknowledgement
versus a real sample, stalled cache writing, and retired publisher events. A
loopback MQTT peer proves actual token-correlated PUBACK timing. The scoped fast
gate excludes Docker/ignored tests. All previous canonical WAL fixtures remain
unchanged; no new record code or second storage parser is introduced.

The isolated Python/Mosquitto rehearsal (`tools/live-config-demo/rehearse.py
--check-operations`) proves idle session health without changed readings, measured
JSON/Sparkplug acknowledgements/backlog, a sealed runtime decision, stale cache
after process exit, a new instance/reset on restart, live mapping/rename cleanup
and a verified WAL. Temporary services use loopback dynamic ports and are removed.

Next: render this shared StatusRead contract in Operate with bounded trends and
existing theme/fallbacks; then a paged read-only WAL Inspect adapter. WAL capacity,
command progress, semantic filters and cross-log drill-down are later UI gates.
