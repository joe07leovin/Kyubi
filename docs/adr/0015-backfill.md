# ADR 0015: Backfill (M2c)

> Task 004 amendment: the collector now uses independent installed-package
> History sessions. The historical in-process collector tests named below were
> retired with that reader path. Focused neutral recovery tests and the unchanged
> package capability/WAL suite qualify the current implementation.


> **Current reading (2026-11-08):** Native historical recovery, gap linkage and bounded pending-
> key confirmation implemented; later admission amendment refines original eviction assumptions.
> Source history capability and secure-history/hardware qualification are not universal.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-10-31
- **Milestone:** M2c (after M3a, before M6)

## Context

Every outage becomes a `DataGap` (ADR 0007, 0008). Many OPC UA servers
keep history for some tags, so values from inside a gap may still exist
on the server. Today they are lost: the gap is final. M2c recovers what
the server still holds, without breaking the four rules: store first,
append only, read only, silence is explicit.

Checked 2026-10-31 on the pinned `opc-plc` image (v2.12.48, digest in
the test setup): `opcplc.dll` names `Historizing`, `HistoryReadData` and
`HistoryReadEvents` once each, and has no history node manager; the
OPC Foundation stack it ships answers `HistoryRead` with
`BadHistoryOperationUnsupported` by default. So `opc-plc` is the
**server without history**. Step 1 confirms this on the wire.

## Decision

### What is recoverable

- **Per channel, history support is detected,** on every (re)subscribe,
  with one `Read` of `AccessLevel` (bit `HistoryRead`, 0x04) and
  `Historizing`, plus the server's `HistoryServerCapabilities/
  AccessHistoryDataCapability`. All three true = recoverable. Logged and
  counted per channel; no record of its own.
- **A gap on a channel without history stays a gap,** and is closed at
  once by a link record with outcome `NotRecoverable { NoHistory }`.
- **Causes:** `Disconnected`, `Silence`, `Overflow` and `Downtime` are
  backfilled. `EncodeFailure` is not: reading the same value again gives
  the same unencodable value (`NotRecoverable { Unencodable }`).
- **Retention horizon:** a gap older than `backfill.max_age` (default
  7 d) is closed as `NotRecoverable { TooOld }` without asking the server.

### How it runs

- **After reconnect,** each open gap span becomes a backfill job. A job
  is `HistoryRead` with `ReadRawModifiedDetails` (`isReadModified =
  false`, `returnBounds = false`), `TimestampsToReturn::Both`, at most
  `backfill.chunk_values` values per request (default 1000), following
  continuation points. On stop or error, continuation points are
  released (`releaseContinuationPoints = true`).
- **Query hints:** gap coverage is possible loss between neighbouring sealed
  readings by channel order ([owner amendment in ADR 0007](0007-connector-events-and-shutdown.md)).
  The existing receive-time metadata (`last_seen` → `detected_at`) remains a
  history-query hint, not the definition of loss coverage. History is in source
  time. The existing request code widens that hint by
  `backfill.skew_margin` (default 5 s) each side; dedupe drops the overlap.
  This amendment changes no request or log encoding. Recovering in-flight values
  after a restart is a separate task; ordered loss accounting does not recover them.
- **Rate limit, live first:** one request in flight per device, at most
  `backfill.max_requests_per_s` (default 2). Backfill pauses while the
  live queue (source → WAL) is above half full, and never shares its
  bounded channel: it has its own, lower-priority, bounded channel into
  the sealing stage. Live readings are never dropped or delayed for it.
- **The log is the queue.** A gap with no link record is pending. On
  startup the adapter replays the raw log (`LogReplay`) from the oldest
  pending gap within `max_age`. No queue file, no extra state.
- **Planning is pure, in core:** `plan_backfill(gap, capability, now,
  config) -> BackfillPlan` (chunks or `NotRecoverable`), and
  `link_outcome(gap, recovered spans) -> Full | Partial`. Requests,
  continuation points, timers and counters stay in the adapter.

### What is sealed

- **The original `DataGap` is kept** (append only). Nothing is edited.
- **Recovered values are new `RawPayload` records** in `<edge>/raw`,
  sealed in order of arrival, `t_origin` = source timestamp,
  `source_quality` from the history `StatusCode`, and a **late** marker
  that says source = backfill and points at the gap's `RecordRef`.
- **One link record per gap, sealed after its values:** gap `RecordRef`,
  values recovered (count), first and last `t_origin`, outcome `Full`
  (whole span answered, no `GoodMoreData` cut short, no Bad result),
  `Partial` (some returned, the rest not: names the reason), or
  `NotRecoverable { reason }`. A `Partial` is retried once after
  60 s, then closes the gap (decision 6). Store first holds: values are fsync'd before the link.
- **Dedupe before sealing:** a history value whose key matches a stored
  reading of that channel inside the widened span is skipped and counted.
  Values queued on the server during the outage (ADR 0008) often arrive
  live after the gap; they are the main duplicates.
- **Dedupe tolerance** (`[backfill] dedupe_skew_ms`, default 5): servers
  round or re-stamp source times, so equality is checked within a skew.
  Same value within the skew: a duplicate; the copy already there (the
  live one) is kept and the history one skipped. **Same-value samples
  closer than the skew are merged**: a signal that truly repeats a value
  within 5 ms keeps only the first stored. Different value within the
  skew: a conflict, not a duplicate; both are stored. An equal value wins
  over a differing one. The skew-matched duplicates are counted and
  recorded with the conflict count in the link record (ADR 0002,
  amendment 8); exact matches are not counted there. 0 restores the
  exact rule. The rule is pure, in core (`DedupeWindow`).

### Read only

- `ReadOnlySession` gains `history_read_raw` (raw only; not processed,
  at-time or events) and `release_continuation_points`.
- `Session::history_update` and the `HistoryUpdate` builder stay banned in
  `clippy.toml`. Only `Session::history_read` is moved to the wrapper.
- The wire allowlist gains `HistoryReadRequest`; `HistoryUpdateRequest`
  stays forbidden. Amends ADR 0008 "Read only, enforced three ways".

### Future MQTT Source (note)

Sparkplug B edge nodes do store-and-forward themselves: after a reconnect
they push buffered metrics with `is_historical = true`. The MQTT Source
maps those to the same late `RawPayload` (source = backfill) and the same
link record against its own gap, using the same core `link_outcome`. It
never asks for history (push, not pull). Kyubi Host (M6) republishes backfilled
values with `is_historical = true`, never as live.

## Plan

| Step | Deliverable | Done when |
|---|---|---|
| 1 | Probe | Done 2026-10-31: see "Probe result"; history server chosen (decision 5) |
| 2 | Core types | Late source, link record, `GapCause`-to-recoverable rule; ADR 0002 amendment 6; encoding golden vectors |
| 3 | Core planner | `plan_backfill`, `link_outcome`, dedupe key; unit + proptest (chunks cover the span exactly, no overlap) |
| 4 | Session | Done: `history_read_raw` (paging, release, timeouts, typed `NotSupported`) in `opcua/history.rs`; allowlist has `HistoryReadRequest`; `history_update` bans unchanged |
| 5 | Capability | Done: per-tag `Historizing` + `AccessLevel` HistoryRead bit, read once per session after (re)subscribe, cached (`HistoryCapabilities`), `Unknown` until read; feeds `HistorySupport`. The server-level `AccessHistoryDataCapability` is not read. No-history gaps closed by the worker (step 6) |
| 6 | Worker | Done: `BackfillWorker` in `opcua/backfill.rs` (per device, own bounded output channel, pause while live is busy, rate limit incl. continuation requests, dedupe, one retry after 60 s, link after values); core `link_outcome` + `DedupeKey` |
| 7 | Wire + test: history | Done: wired into `kyubi run` (`run_backfill.rs`): the source publishes session, nodes and per-tag support to a `BackfillHub` after each (re)subscribe and on a reactivated session, withdraws it when the connection is lost; one task per device feeds the worker the open gaps of its channels from the raw log (startup and each reconnect, 5 s after it so queued live values are stored first); stored-window dedupe = detached log reader + recent sealed keys; the sealing stage serves backfill on its own queue after live. Same timestamp, different value: both stored, warning logged; durable since amendment 8 (decision 3). Test `kyubi-bin/tests/backfill_history.rs`: in-process async-opcua server with history, cut 20 s, outage gap closed by one `GapRecovery` Full, sawtooth clean in source-time order, `read --gaps` shows RECOVERED (`Full`, `Partial`); a `NotRecoverable` link shows `NOT RECOVERABLE` with its reason |
| 8 | Test: no history | `opc-plc`: every gap closed `NotRecoverable { NoHistory }`, no `HistoryRead` sent per channel without support |
| 9 | Wire + load | Allowlist with `HistoryReadRequest`, no `HistoryUpdateRequest`; live latency during a 1 h backfill within 10 % of baseline |

## Consequences

- Gaps shrink where the server keeps history; the log says what was
  recovered, when, and from where, and the original silence stays visible.
- Two new hash-encoded shapes: a format amendment while real (soak) data
  exists, so it must be additive (new codes, old records decode unchanged).
- A recovered value has `t_wall` long after `t_origin`. Consumers that
  order by `t_wall` see it late; KairOS and Parquet (M6b) must use the
  late marker.
- One more allowed service on the wire; the read-only proof grows by one
  request type, not by any write.

## Decisions on the open points (decided 2026-10-31)

Where one differs from the text above, this section wins.

1. **Late marker:** a new `LateDelivery` variant `Backfill { gap:
   RecordRef }` beside the operator one (amendment 6: new option tag value 2;
   old records decode unchanged).
2. **Link record:** a new `RecordType` code `GapRecovery` (6, not 5: 5 is `MappingChange`; ADR 0002, amendment 6). It is not a
   check, and it is sealed at the edge.
3. **Dedupe key:** channel + source timestamp + value; status is
   excluded (a value re-stamped Uncertain by history is still a duplicate).
   Same timestamp, different value: store both and flag a conflict (never
   drop a differing value). The flag is durable: the link record (type 8, ADR 0002
   amendment 8) holds the conflict count and the first conflict (channel,
   both source times, both values). Limits: only conflicts seen during
   that recovery, and only the first in full. `read --gaps` shows the count. Lookup only at the gap edges, widened by the
   skew margin, in a bounded in-memory window; no per-channel time index.
4. **Link record goes in the raw log** (`<edge>/raw`): it describes raw
   data and is sealed at the edge (ADR 0004).
5. **History server for tests:** CI uses an async-opcua in-process
   server with a test history node manager (deterministic). Prosys
   Simulation Server and CODESYS Trend recording are manual checks before
   a release (CODESYS needs a licence, P-4).
6. **Partial:** retry once after 60 s (`backfill.retry_after`), then close
   the gap as `Partial`. No further retries.
7. **Defaults, all configurable:** `max_age` 7 d, `chunk_values` 1000,
   `max_requests_per_s` 2, `skew_margin` 5 s. One backfill per device at a
   time, always below live priority.
8. **Kyubi Host:** backfilled values appear on the log face only, never on live
   MQTT topics. A separate backfill topic may come later (M6).

## Probe result (step 1, 2026-10-31)

`crates/kyubi-connectors/tests/it/history_probe.rs`, against the pinned
`opc-plc` (v2.12.48), anonymous, security None, node `StepUp`:

| Check | Answer |
|---|---|
| `AccessLevel` | 3 (CurrentRead, CurrentWrite): HistoryRead bit 0x04 not set |
| `Historizing` | false |
| `AccessHistoryDataCapability` | false |
| `HistoryRead` (`ReadRawModifiedDetails`, last 60 s) | service succeeds; result `BadHistoryOperationUnsupported` |

As expected: `opc-plc` is the server without history, and the
capability check (all three true) already rules it out before any
`HistoryRead` is sent. The probe is the only test that sends one; it uses
a raw client because `ReadOnlySession::history_read_raw` arrives in step 4.

## As built (after step 7)

### Names in code

`NotRecoverable { NoHistory }` in this ADR is
`RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory)` in
`kyubi-core` (`gap_recovery.rs`); likewise `TooOld` and `Unencodable`.

### Step 8: no history (2026-11-01)

- `kyubi-bin/tests/backfill_no_history.rs`, against the shared `opc-plc`
  (`StepUp`) through the recording proxy: two cuts (two reconnects), then a
  restart (a third, with a `Downtime` gap).
- Every gap is closed by exactly one `GapRecovery`,
  `NotRecoverable(NoHistory)`, no values, no dedupe summary; the last
  stop's own closing gap stays open (no run after it). No late reading is
  sealed. The proxy sees no `HistoryReadRequest`: the per-tag capability
  (step 5) closes the gap before any request. Reconnects and the restart
  do not close a gap again (no retry storm): the log is the queue, and a
  gap with a link is no longer pending.

### Shutdown mid-backfill (2026-11-01)

- `RawHistoryQuery::stop` (the run's cancellation token): once it fires,
  no further request is sent, the one in flight is abandoned, the
  continuation point held is released (`releaseContinuationPoints = true`,
  bounded by the request timeout), and the read ends `Stopped`. Before,
  the worker's future was dropped and the point was only freed with the
  session.
- The worker no longer drops a job from outside: the job sees the stop,
  hands nothing more to the sealing stage, and sends no link. Values sealed
  before the stop stay (store first); the gap has no link, so it is still
  pending and the next run reads it again, dedupe skipping what is there.
- Test (`backfill_history.rs`, second test): history answered 5 values per
  request, SIGTERM while a job pages; exit 0, no link for the job's gap;
  the next run closes every pending gap once, `Full`, and the sawtooth over
  both runs is clean in source-time order.

### Last seen after backfill (ADR 0007, "As built")

The restart scan takes each channel's newest record in log order and its
`t_wall` (a gap's `detected_at`). A recovered value is sealed late, but its
`t_wall` is its arrival, not its source time, so log order and `t_wall`
still agree and the `Downtime` gap's start never moves back into a
recovered gap. Pinned by a unit test in `kyubi-bin/src/run.rs`. No
change.

### Read ordering

- `RowReader::rows_since` (and so `GET /rows`, M4) returns rows in id
  order: the order they were sealed. Not source-time (`t_origin`) order,
  not receive-time (`t_wall`) order. After backfill, recovered values
  follow live values that are later in source time. Each recovered row
  carries `late = Backfill { gap }` and its source time in `t_origin`; a
  consumer that wants source-time order sorts by `t_origin` (as the step 7
  test does). This is the guarantee, not a defect.
- `kyubi read` shows the same id order, each reading timed by its
  `t_wall` (`--since` filters on it too). A recovered value appears where
  it was sealed, at its arrival time; the text and JSON views do not yet
  show its source time or the late marker.

## 2026-11-06 configuration and admission amendment

Native per-connection history request budgets now use the existing reviewed
settings-file/F1 authority; see [connection setup](../adapter-connection-setup.md).
The cross-chunk emitted-key budget retains its prior 100000-entry default but
never blindly evicts an unconfirmed key. At capacity, bounded candidate membership
is checked through the sole writer's verified live WAL reader, scoped to the
active endpoint epoch. A failed/partial scan confirms nothing. The worker retains
its already-read bounded page while waiting at the configured pause interval;
local pressure does not consume the protocol-failure retry or close the gap.
Cancellation or a closed delivery channel leaves the unfinished gap open.
The optional stored-readings port method defaults to no confirmation for existing
implementations; those providers must implement confirmation to progress beyond
their configured pending-key budget. No WAL record or approval format changes.
The native pressure check streams retained evidence rather than introducing a
second index/store. Small budgets trade memory for more scans and slower recovery.
History-capable wire/hardware qualification remains separate from no-history
simulator setup and deterministic worker tests. The historical status above is
retained; this amendment is not a claim that every proposed step is qualified.
