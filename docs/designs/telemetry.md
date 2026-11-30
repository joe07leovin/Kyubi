# Telemetry: proving every reading and Kyubi's own health

Status: design, not built (2026-11-30, third draft after the approver's review of the second). Replaces the
rejected attempt at hole 34 (`main-work/hole-34`: a 2-second run, 8-byte payloads and a
wall-clock pass mark).

Owner's principle: no AI can make up for telemetry that is missing. For every tag Kyubi must be
able to say "this is complete", or say exactly what is missing, why, and how much; and it must
say the same about itself.

Four parts, one design. Each reuses what is already on main:

| Already on main | Where | Used by |
|---|---|---|
| `DataGap` with `GapCause` (disconnected, silence, overflow, downtime, encode failure, reconfiguration, disk low) and `Lost` | kyubi-core `gap.rs`, `config/kinds.toml` `[[gap_cause]]` | 1, 2 |
| `GapRecovery` (a gap filled from source history) and the backfill of disconnected/silence gaps, with a plan budget | kyubi-history-contract `gap_recovery.rs`, `backfill.rs` (`plan_backfill_bounded`), kyubi-collector `run_backfill.rs` | 1, 2 |
| Report by exception at sealing, with a heartbeat, and the `FoldedReadings` receipt | kyubi-collector `reporting/`, `config/reporting.toml`, kyubi-observation-contract | 1 |
| The profiler's per-tag pace and its "off-rate" check | kyubi-profiler `profile.rs` (`PACE_LEARN`, `Checks::rate_factor`) | 1 |
| `SourceLifecycle` (open, failed, outage, restored) sealed by the host for every source | kyubi-core `source_lifecycle.rs` | 2, 3 |
| Status snapshot: values and bytes sealed, rates, append time, backlog, held/waiting/down, storage and reserve | kyubi-adapter-contract `operations.rs`, kyubi-collector `operations.rs`, `ops_metrics.rs` | 3 |
| Host-side delivery hooks: `delivered`, `state`, `outage`, `recovered`, `set_aside`; output restarts with an hourly budget | `PublishObserver` in `operations.rs`, kyubi-sink-process `supervise.rs`, `refusal.rs` | 2, 3 |
| Alarm hand-off with collapsing and dropped count | kyubi-collector `run_alarms.rs`, kyubi-core `alarm.rs` | 1, 3 |
| Health guard engine sealing `HealthEvent` (memory, CPU, disk, lag) | kyubi-health | 3 |
| Per-source flow read side (rates, reconnects, gaps over 24 h) and the log's own account | kyubi-screen-reads `flows.rs`, `kept.rs` | 2, 3 |
| Gaps written on outputs (gap shape with cause, from, detected, lost) | kyubi-clr `output.rs` (`Shape::Gap`) | 2 |
| Schema-driven protobuf at run time: `.proto` compiled by `protox`, messages built with `prost-reflect` | native-grpc `lib.rs` (`load_schema`), kyubi-mqtt tests | 3 |
| HTTP output package (POST with TLS, deadline, endpoint check, no credential forwarding) on the shared package library kyubi-http-sink (`package = true`, so only packages may use it) | native-webhook, kyubi-http-sink | 3 |
| The collector's sole raw writer and its sealing channel (`AuditRequest`, `seal_record`), which already seals `SourceLifecycle` for the source host | kyubi-collector `run_reload.rs:15-41`, `run_sources.rs:270` | 2 |
| Kind delivery gates: an output is handed a kind only if it declares the kind's capability; otherwise the host skips it | kyubi-sink-process `lib.rs` (`Gates::undeclared`) | 2 |
| Injectable storage with fault injection; segment size, batch limits, compression; frame header 13 bytes | kyubi-wal `storage.rs`, `testing.rs`, `config.rs`, `frame.rs` (`FRAME_HEADER_LEN`) | 4 |
| Retention planner (days or GB, only delivered closed segments), not wired | kyubi-wal `retention.rs` (hole 75) | 4 |

Found while checking (fix with part 2): `run_disk.rs` seals an `Overflow` gap with a `Lost`
count, but `DataGap::encode` writes the count only for `DiskLow`. In a release build the count is
silently dropped from the log; in a debug build the `debug_assert` fires at sealing. The unit
test (`run_disk.rs` around line 929) checks the in-memory gap, not the sealed one.

## Record changes, all in one place

There is no "body version" in the encoding. A changed record gets a **new kind code**, as ADR
0002 amendments 6 and 8 did (`GapRecovery` 6, then `GapRecoveryDedupe` 8: one Rust type, two
names, the old code still decoded and re-encoded exactly as sealed). Each change below needs:
a row in `config/kinds.toml`, an ADR 0002 amendment, and a known-answer fixture from
`tools/kat/kat.py` (independent Python) checked by the Rust known-answer tests. Codes are the
next free ones when built (39 onward today) and are never reused.

| Record | Code | Log | Body | Fixtures |
|---|---|---|---|---|
| `DataGapCounted` (new name of `DataGap`) | new | raw | the `DataGap` body (code 2) followed by `how` (`u8`: counted 1, estimated 2, unknown 3); for counted and estimated: values (`u64`), first and last time (`i64`); for estimated also the `RecordRef` of the `ExpectedCadence` used; for cause `Refused`, a fixed reason code text | one per cause (8 causes), plus one estimated and one unknown |
| `GapCause::Refused` | gap cause 8 | | `[[gap_cause]]` row, name `refused`, word `refused at intake` | inside the above |
| `ExpectedCadence` | new | evidence | channel, style (`u8`), interval ms (`u64`), tolerance ms (`u64`), origin (`u8`: declared 1, learned 2, confirmed 3), actor text when confirmed | declared, learned, confirmed |
| `DeliveryGap` | new | raw | output id text, cause (`u8`: held 1, stopped 2, set aside 3), state (`u8`: open 1, closed 2), first and last log position, record count (`u64`), first and last time | each cause, open and closed |
| `OutputLifecycle` | new | raw | output id text, event (`u8`: started 1, crashed 2, restarted 3, stopped at limit 4), attempt (`u32`), fixed cause text | each event |
| `SegmentRetired` | new | evidence | log id, first and last envelope id, last hash, record count, archive receipt text | one |
| `LogKind::Evidence` | log kind 8 | | genesis of a new log that never retires (part 4) | its genesis |

Rules for `DataGapCounted`: every gap Kyubi seals from now on uses it, so every cause carries
`how`. Code 2 records already sealed decode as before (the `DiskLow` count included) and are
never rewritten. The `Overflow` bug is fixed by this, not by changing code 2.

Readers to update (none may treat the new codes as unknown):
- Rust, decoding or matching `DataGap`: kyubi-core (`gap.rs`, `record.rs`, `build.rs` cause
  table, `tests/codec.rs`), kyubi-presentation (`build.rs`, `arrow.rs`, `tests/gap_causes.rs`),
  kyubi-payload, kyubi-clr `output.rs`, kyubi-collector (`log_view.rs`, `run.rs`, `run_disk.rs`,
  `run_backfill.rs`, `run_recovery.rs`, `run_reload.rs`, `reporting/`), kyubi-history-contract,
  kyubi-history, kyubi-connectors `opcua/`, kyubi-source-process `outage.rs`, kyubi-sink-process,
  kyubi-screen-reads `flows.rs`, kyubi-role-screen front-door views, kyubi-role-central
  `cross_site.rs`, kyubi-gateway `observation.rs`, kyubi-mqtt (publisher, Sparkplug), the rules
  engine, kyubi-formula, kyubi-expr `history.rs`, native-parquet `archive.rs`, kyubi-base
  `inspect.rs`, kyubi-front-door `fake_plant.rs`.
- Rust, the new log kind `Evidence` (code 8, name `evidence`): kyubi-core `log.rs` (`LogKind`
  variant, `from_code`, `from_name`, `as_str`, the new `retires`, and the test
  `log_kind_codes_are_fixed`), `record.rs` test `no_two_log_kinds_share_a_code_or_a_name` (around
  line 470), the collector's log opening and replay (a log of its own, as `definitions_log.rs`
  does for definitions), kyubi-screen-reads `kept.rs` (one account per log).
- Rust, the new kinds `ExpectedCadence`, `SegmentRetired`, `DeliveryGap`, `OutputLifecycle`:
  their owners' kind lists, `config/kinds.toml` rows with `logs = ["evidence"]` or
  `logs = ["raw"]`, and kyubi-collector `run_reload.rs` `validate_record` (the kinds the raw
  writer accepts).
- Outside Rust: `tools/kat/kat.py` (new fixtures; today it has gap fixtures for disconnected and
  reconfiguration only, none with a count; add `EVIDENCE = 8` beside `RAW, DERIVED` at line 31,
  and `REFUSED = 8` beside the `GapCause` codes);
  `web/src/strings/en.ts` `KEPT_KINDS` (line 94: plant words for every new kind, or the screen
  shows the code name: `DataGapCounted` "Gaps", `ExpectedCadence` "Expected rates",
  `DeliveryGap` "Delivery gaps", `OutputLifecycle` "Output starts and stops", `SegmentRetired`
  "Removed old records"); `config/data-views.toml` view `log_kinds` (counts by kind; no new
  column, but its test covers the evidence log);
  `web/src/strings/en.ts` (`gap: (cause)` shows the cause word; check it reads well for every
  word, `refused at intake` included, and add the loss text "about N" for estimated, "N" for
  counted, nothing for unknown), `crates/native-parquet/tests/readback.py` (the gap row gains
  lost values and `how` columns).
- An architecture test fails the build if a `[[gap_cause]]` or `[[kind]]` row has no fixture.

---

## 1. Per-tag freshness

**What.** A tag whose source promises a cadence gets one, sealed in the log. When such a tag
misses it, Kyubi seals a `Silence` gap for that tag, raises one collapsed alarm per source, and
the screens show it as late. The next reading closes the gap, as every gap closes today. A tag
whose source sends only changes is never judged by time.

Cadence styles (what the package declares, as data in its `policy.toml`, never code):

| Style | Meaning | Silence gap when |
|---|---|---|
| `polled` | Kyubi asks every N ms (N from a named setting, e.g. `poll_ms`) | no answer for N × factor + margin |
| `by_exception` | the source sends only changes: OPC UA monitored items (the adapter uses trigger `StatusValue`, `opcua/subscription.rs`), Sparkplug, MQTT, deadband subscriptions | never by time alone; only what the session says (dead session, death certificate, sequence gap), which already becomes source-wide `Silence` or `Disconnected` gaps |
| `by_exception` with `heartbeat_ms` | the source also guarantees a send at least every N ms (a device set to publish periodically) | no reading for heartbeat × factor + margin |
| `event` | rare by nature (alarms, counters, batch ends) | never; shown as "event" |

The OPC UA publishing interval and keep-alive are about the subscription, not the tag: a live
subscription with a quiet item means "unchanged". So OPC UA tags are `by_exception` unless the
site declares a heartbeat, and no per-tag `Silence` gap, and so no per-tag history read, comes
from a quiet OPC UA item.

Learned cadence, without false gaps: a tag in a source that declares no style is watched by
the shared pace type (running mean and spread of the interval). Once the spread is inside a set
limit for a set number of readings, the collector seals an `ExpectedCadence` with origin
`learned`. A learned cadence **never seals a gap**: a missed learned deadline only counts the
tag as "late" on its source (screen and part 3). A person confirms it on the tag's screen,
which seals `ExpectedCadence` again with origin `confirmed`; only then do missed deadlines seal
`Silence`. Declared cadences are sealed when the source opens. Nothing is relearned silently.

Kyubi's own deadband folding (`reporting.toml`) must not make a tag look late: freshness
watches **arrival before folding**, so a folded reading moves the deadline just as a sealed one.

**Where.**
- kyubi-core: `ExpectedCadence` kind and the evidence log (see "Record changes").
- kyubi-observation-contract: the shared pace type (mean, spread, learned-after count), moved
  out of kyubi-profiler. Both the profiler and the collector already depend on this crate, and it
  depends only on kyubi-core, so freshness takes no dependency on the profiler.
- kyubi-adapter-contract: a `cadence` table in the package policy (style, the setting that holds
  the interval, optional `heartbeat_ms`); validated with the other policy limits.
- kyubi-collector: new `freshness.rs` at the sealing boundary next to `reporting/` (the place that
  seals per-channel raw gaps and holds per-channel state). Fed after a batch is durable.
  Restart: the cadences are read from the evidence log, and the last record per channel as
  `run.rs` already finds it for `Downtime` gaps.
- `config/reporting.toml`: a `[freshness]` table (factor, margin, learn readings, spread limit);
  the watched-tag bound reuses `limits.points`.
- Screens: `ReadingView.gap` already shows a tag whose latest record is a gap; add cadence,
  style and origin to the tag view (kyubi-engine-api `views.rs`), a "confirm cadence" action,
  and per-source counts of late, gapped and not-watched tags on `SourceView`.
  `ScreenSettings.stale_after_ms` stays only as the fallback for a tag with no cadence.

**Cost (only what changes).** Deadlines sit in a timer wheel keyed by due time. A reading only
moves its own tag's deadline (O(1); the old entry is skipped lazily when it comes due). A tick
looks only at the slot that is due. Nothing walks all tags. Memory is fixed per watched tag.

**Why.** Today `Silence` is raised only for a whole source. A polled tag that stops answering on
a live connection is invisible: the profiler's off-rate check fires only when the late reading
finally arrives. A per-tag `Silence` gap reuses the gap views, the outputs' gap shape and the
backfill.

**Blast radius.** New `Silence` gaps on polled and heartbeat tags only, so outputs that send gaps
send more of them, and the backfill sees more requests. The backfill budget
(`plan_backfill_bounded`, history-contract `backfill.rs:137`) refuses plans past its chunk
limit and keeps the gap pending; this design relies on that and tests it (below).

**Downstream.** Part 2 uses the cadence to estimate how many readings a gap lost. Part 3 exports
late and gapped counts per source. Part 4 uses the cadence to find high-rate tags. Rules can
read a `Silence` gap like any gap. Ask can answer "which tags went quiet today".

**Tests (rules 14).**
- Load: 100,000 watched tags at mixed cadences in the collector test harness; a tick's work is
  counted and equals the number of due deadlines, not the tag count; per-reading work is a
  constant count.
- Failure: a polled tag stops while its source stays up, so one `Silence` gap and one alarm, and
  the next reading closes it; a source dies, so source-wide gaps only, no duplicate per-tag
  `Silence`; a restart with a sealed cadence, so no relearning and no false gap in the first
  interval; the wall clock jumps forward or back, so deadlines run on the monotonic clock and
  nothing fires; an OPC UA item unchanged for an hour on a live session, so no gap and no
  history read; a learned cadence missed, so "late" counted and no gap sealed.
- Hostile: a package declaring 0 ms or a cadence beyond the stated maximum is refused at review;
  a source inventing channel ids past `limits.points`, so the extra ones are counted as "not
  watched", never kept; a Silence flood (100,000 confirmed tags miss at once on a source with
  history), so exactly one gap per tag is sealed, the backfill admits plans only up to its
  budget and keeps the rest pending (counted), and readings offered = readings sealed on the
  other sources during the flood.

**Not covered.** A value that keeps arriving but is frozen (stuck sensor) is the profiler's
job. Source clocks are not trusted for freshness (arrival time only). A by-exception tag with no
heartbeat that stops changing cannot be told from a dead sensor by time; only the session says.

---

## 2. Gaps as numbers

**What.** Every gap carries a number: how many readings were lost, counted where Kyubi knows,
estimated from the sealed cadence where it does not, and said to be unknown otherwise. Each one
has a cause, first and last time, and the count. They are model records like any other:
queryable, sent on outputs, and filled by recovery where history allows.

| Cause | Today | Change |
|---|---|---|
| disconnect | `Disconnected` gap, no count | estimated count from the cadence |
| disk full | `DiskLow` gap with a counted `Lost` | sealed as `DataGapCounted`, counted |
| overflow | `Overflow` gap; the count is dropped at sealing (bug above) | counted |
| silence (part 1) | source-wide only | per tag, estimated |
| refused at intake | not a gap | new cause `Refused`: the host or the language profile refused a value for this tag; counted, with the reason code |
| held output | `DestinationState::Held`, shown on screen, not sealed | `DeliveryGap` |
| refused at output (set aside) | counted in `refusal.rs`, not sealed as a gap | `DeliveryGap` |
| output crash and restart | restarts counted against an hourly budget in `supervise.rs`, not sealed | `OutputLifecycle` |

Two kinds of gap, kept apart because they mean different things:
- `DataGapCounted`: the reading never reached the log. Per tag.
- `DeliveryGap`: the reading is in the log but did not reach one output (held, stopped, set
  aside). Sealed when the state starts and again, closed, when it ends. Per output, not per tag:
  a held output would otherwise cost one record per tag. The per-tag count is a query over the
  position range.

Crash and restart (WANT 2a3c, "the host seals ... package crash/restart ... as records"):
sources already seal it through `SourceLifecycle`. Outputs get `OutputLifecycle`, sealed by the
host in `supervise.rs` on start, crash (with its fixed cause text), restart and stop at the
restart limit. Counters in part 3 are read from these, never kept only in memory.

An estimate is never shown as a count.

**Where.**
- kyubi-core `gap.rs`: `DataGapCounted` and `Refused` (see "Record changes").
- kyubi-collector `run_disk.rs`, `run.rs` (`loss_gap`), `run_sources.rs`: seal counts.
- kyubi-adapter-contract `operations.rs`: a new port `DeliveryEvidence` with one method,
  `offer(&self, event: DeliveryEvent) -> Offered` (taken or full). It never blocks and never
  waits for the seal. kyubi-adapter-contract owns the `DeliveryGap` and `OutputLifecycle` kinds,
  with a delivery gate (capability `delivery_evidence`, undeclared = skip).
- kyubi-sink-process `supervise.rs` and `refusal.rs`: call the port, injected the way
  `PublishObserver` already is (`Supervisor::observed`, `ProcessSink`), as
  `Supervisor::evidence(Arc<dyn DeliveryEvidence>)`. kyubi-sink-process still holds no log
  handle (its `lib.rs` header says so, and that stays true).
- kyubi-collector: the one implementation, `DeliveryEvidenceQueue`: a bounded channel (size from
  settings) drained by one task that calls `run_reload::seal_record` into the **raw log**
  through the sole raw writer's `AuditRequest` channel, exactly as `SourceLifecycle` is sealed
  today. If the channel is full, `offer` says so and the host keeps the running counts, so the
  next record carries the total and the number is never lost; drops are counted in part 3.

No loop. Outputs read the raw log and this evidence goes into the raw log, so evidence must never
make more evidence. Three rules, all in the host:
1. Outputs see these two kinds only if they declare `delivery_evidence` (the existing gate,
   `Gates::undeclared`). Most outputs never see them.
2. An output never receives evidence about itself: the host skips a `DeliveryGap` or
   `OutputLifecycle` that names its own output id, and moves its position past it.
3. A refused or set-aside evidence record never opens a `DeliveryGap`; it is only counted (the
   set-aside store and part 3). So delivering evidence cannot cause new evidence.
Also, a `DeliveryGap` is sealed per state change (start, end), never per record, so its count is
bounded by state changes, not by traffic.

Test (kyubi-collector, counted, no timing): outputs A and B both declare `delivery_evidence`; A
sets aside every record, B refuses every evidence record. Send N readings, stop the source, let
both reach the head. Pass: A received no record naming A; exactly one open `DeliveryGap` for A;
B opened no `DeliveryGap` for the evidence it refused, and its set-aside count equals the
evidence records it was handed; one more full delivery pass leaves the log head unchanged
(nothing new sealed).
- kyubi-screen-reads: a `gaps` read side (per tag and cause: count, lost by `how`, first and
  last, open now; per output: delivery gaps and lifecycle), fed by the shared follower, bounded
  by `max_channels`, counted beyond. Exposed through the front door as a view and to Ask the data
  (item 17) as a table.
- kyubi-clr `output.rs`: the gap shape gains `how`; `DeliveryGap` becomes a shape outputs may
  declare (hole 60 already makes each output declare what it sends).

**Why.** "A gap happened" is not proof. "Tag X lost about 412 readings (estimated from a 1 s
cadence) between 10:02 and 10:09 because of a disconnect, of which 398 were recovered" is.

**Blast radius.** Five new kind codes, one new gap cause and one new log kind (ADR 0002
amendment). Every reader listed under "Record changes" changes. Outputs whose agreement lists
gap fields need a new contract version.

**Downstream.** Outputs carry loss to historians and the cloud. Rules can fire on loss above a
limit. The Decisions screen (hole 51, "accept the loss") gets the number it needs.

**Tests (rules 14).**
- Known answer: every fixture in "Record changes" from `kat.py`, decoded and re-encoded by Rust
  to the same bytes and hash; code 2 fixtures unchanged.
- Load: a held output for 1,000,000 records seals exactly two `DeliveryGap` records and nothing
  per tag; the gaps read side at 100,000 tags stays inside its bound.
- Failure: overflow sealed and read back from the log with its count (the bug above, as a
  round-trip test); disk full then resumed; an output held, re-signed and released; an output
  that sets aside one record in a hundred, so the counts equal the set-aside store; an output
  that crashes three times, so three `OutputLifecycle` crash records and the restart count in
  part 3 equals them; a crash while a `DeliveryGap` is open, so it is closed on restart from the
  delivered position; the evidence queue full, so the next record carries the running total and
  the drops are counted; the no-loop test above.
- Hostile: an unknown cause code is refused (as today); a package cannot set a lost count (the
  host counts); counts saturate, never wrap; a refused value with a huge or malformed payload is
  counted, never stored or echoed.

**Not covered.** Values a device never produced (its own scan overrun) are invisible unless the
device reports them. An estimate for a `by_exception` tag without heartbeat, or an `event` tag,
is always `unknown`.

---

## 3. Kyubi's own health, through one port

**What.** One neutral metrics set, built from what the host already observes, exported in
OpenTelemetry (OTLP metrics, protobuf or JSON) or Prometheus text. The format is a profile, as
data; the transport is a choice per connection (pull or push).

| Metric | Today | Change |
|---|---|---|
| readings and bytes per second in, per source | `SourceStatus.received_values`, `payload_bytes`, `values_rate` | none |
| records per second out, per output | `DeliverySizes.records_per_second` | plus bytes out |
| delay: source time to receive, receive to sealed, sealed to delivered (per output) | not measured | three histograms |
| backlog per output | `FaceStatus.backlog_records` | none |
| held, waiting, down, stopped outputs | `DestinationState` | gauges by state |
| disk free, reserve, intake paused, set aside | `StorageObservation` | none |
| restarts (sources, outputs, the process) | source epochs; output restarts not sealed | counted from `SourceLifecycle` and `OutputLifecycle` |
| errors | append failures, alarms raised and dropped | counts by severity; set aside per output |
| late, gapped and not-watched tags per source (part 1); lost per cause and `how` (part 2) | none | counters |
| append latency | last and worst only | histogram |

**How a snapshot reaches the format.** Not through the log and not through `MetricList`:
`MetricList` is built from log envelopes (kyubi-clr `writer.rs:294`) for Sparkplug outputs, and
these metrics are not envelopes.

```
 collector ops_metrics ──► MetricsRead::snapshot() ──► MetricSet (plain values, one per call)
                                                          │
                     kyubi-telemetry-format::encode(&MetricSet, &FormatProfile) ──► bytes + content type
                                                          │
                     pull: front door GET /metrics        push: sink host ──► Snapshot op ──► any
                                                                output package that declares it
                                                                (HTTP today: native-webhook)
```

- kyubi-adapter-contract `operations.rs`: `MetricSet` (name, kind counter/gauge/histogram, unit,
  attributes, values) and a `MetricsRead` port beside `StatusRead`. Attributes are only source,
  output and adapter ids (validated names), never tags: cardinality is bounded by configuration.
- `config/metrics.toml`: metric names, units and descriptions as data, so the list is a pack's
  starting content, not a closed set in code.
- kyubi-collector `operations.rs` and `ops_metrics.rs`: snapshot to `MetricSet` (one pure
  function, O(sources + outputs)); histograms as fixed buckets (bounds from settings), one atomic
  add per observation. `PublishObserver` gains `delivered_delay`; the host calls it in the
  delivery path, so no package changes.
- New crate `kyubi-telemetry-format` (depends on kyubi-adapter-contract, `protox`,
  `prost-reflect`; already in the lock file). One encoder for each family, driven by profile
  files, never per-format generated code:
  - protobuf family: the published OTLP `.proto` files (Apache-2.0) ship as profile data under
    `config/telemetry/otlp/`; at load they are compiled with `protox` into a descriptor pool,
    the way native-grpc `load_schema` does. The profile maps `MetricSet` fields to message
    paths (resource, scope, metric, sum/gauge/histogram, data point). Messages are built as
    `prost_reflect::DynamicMessage`; `otlp-protobuf` encodes them as bytes and `otlp-json` as
    the protobuf JSON mapping (the `serde` feature native-grpc already uses). A later OTLP
    version is new profile data, not new code.
  - text family: `prometheus-text` is a profile of a generic line encoder (name rule, type
    words, label escaping table, histogram suffixes as data).
  - No OpenTelemetry SDK and no code generated from the OTLP files.
- Transports:
  - pull: `GET /metrics` on the front door (kyubi-front-door), behind sign-in or a scoped read
    token, through the existing limiter.
  - push: an output like any other, so transport and format stay apart. A new sink capability
    `Snapshots` and operation `Snapshot { body, content_type, taken }` in kyubi-adapter-contract
    `adapter_sink.rs`. The host (kyubi-sink-process) takes an injected port `MetricsFeed`
    (`encoded(&self, format) -> EncodedSnapshot`), asks it every interval with the format the
    connection chose, and sends one `Snapshot` to the package. The collector implements
    `MetricsFeed` with `MetricsRead::snapshot` plus `kyubi-telemetry-format::encode`, so neither
    kyubi-sink-process nor the package holds format code. native-webhook declares `Snapshots`
    and POSTs the bytes with their content type through kyubi-http-sink, as it already does (a
    package using the package library: allowed). An MQTT or file output can declare it later
    with no change here. Snapshots are not log records: no position, no replay; the host keeps
    at most one waiting snapshot (a newer one replaces it) and counts the replaced ones.
  - Architecture: kyubi-telemetry-format is a plain library (no `package`, no `family`); only
    the collector and the front door depend on it. No generic crate depends on kyubi-http-sink
    (`architecture.rs` `generic_crates_depend_on_no_protocol_codec_or_package` stays green).
  - Telemetry never blocks intake or delivery.
- Metrics are caches (as `operations.rs` says of snapshots). Every state change behind them is a
  sealed record: `DataGapCounted`, `DeliveryGap`, `OutputLifecycle`, `SourceLifecycle`,
  `HealthEvent`. A dashboard can be rebuilt from the log; the log never depends on the exporter.

**Cost (only what changes).** Counters and histogram buckets move on events. An export reads
O(sources + outputs + buckets). Nothing is per tag.

**Why.** WANT 2a3c asks for one metrics endpoint exporting the status numbers; none exists (no
Prometheus or OTLP code on main). Plant teams already run a monitoring stack; Kyubi should show
up there in that stack's language.

**Blast radius.** A new route on the front door and a new sink capability and operation, both off
by default. One histogram add per confirmed batch in the delivery path. One new crate.
native-webhook gains one operation handler; other packages are unchanged.

**Downstream.** The health guard can watch the delivery delay histogram. Nexo can collect every
site's set over the sealed link. The warm standby can read `up` and heartbeat age.

**Tests (rules 14).** No pass mark is a time or a rate.
- Load: 256 sources and 64 outputs; an export's work is counted and is independent of the tag
  count. A scrape flood of 1,000 requests against a limiter budget of B: refusals counted by the
  limiter = requests − admitted, admitted ≤ B per window, and over the same run readings offered
  by the test sources = readings sealed.
- Failure: push target down, hanging or returning 500, so the queue stays bounded, drops are
  counted, the failure is logged once, and readings offered = readings sealed; the snapshot is
  stale, so the export says so (`Freshness::Stale`), never old numbers as current.
- Hostile: an unauthenticated scrape is refused; an adapter id with characters meant to break
  Prometheus text or a label is refused by the name grammar and escaped by the profile; an
  oversized OTLP response is cut off by the client's limit; a profile naming a message path
  not in the descriptor pool is refused at load.
- Agreement: each profile's output decoded by an independent reader (OTLP bytes decoded against
  the published descriptor; Prometheus text parsed back).

**Not covered.** Traces and logs in OTLP (metrics only; trace ids are hole 74). Per-tag metric
series (on purpose). Alerting rules in the monitoring stack (the site's own choice).

---

## 4. High-rate proof and the retention tier (hole 34)

**What.** A load test that proves sealing at high per-tag rates by **counted work**, run long
enough to roll segments with realistic payloads. Its timing numbers are recorded, never used as
pass marks (a pass mark on a shared machine is a race, and races are faults).

Pass or fail on counts only:
- every reading is in the log exactly once, in order per tag (a per-tag sequence number in each
  payload), and replay returns the same count;
- the chain verifies from genesis across every segment;
- `fsync` count = data syncs per batch plus directory syncs per segment roll, as the writer's
  design says;
- segments rolled = bytes written divided by the configured segment size (at least three rolls,
  at the production segment size, not a shrunk one);
- disk bytes per reading = `FRAME_HEADER_LEN` (13, `frame.rs:24`) + the envelope's encoded
  length, computed by the real encoder for each payload in the mix and summed (or less with
  compression); compared with the bytes the counting storage saw;
- appends = batches; no batch over `max_batch_records` or `max_batch_bytes`.

Recorded, not gated: readings per second, MB per second, append latency p50, p99 and max, peak
memory, disk bytes per reading, OS, file system kind (`fs_kind.rs`), CPU count. Written to one
result file per run under the target folder and printed. A later run shows the change from the
last; it never fails on it.

Load shape, as data (`testdata/high-rate.toml`): tag count, rate per tag, a payload mix drawn
from what real sources send (8-byte numbers with source time and quality, booleans, short text,
200 to 600-byte JSON documents like a Sparkplug-derived sample), and a total in bytes (not
seconds) so the length is set by segment rolls, not by the machine's speed.

Two levels:
- WAL level (kyubi-wal `tests/high_rate.rs`): through a counting `Storage` wrapper beside the
  fault-injecting one in `testing.rs` (writes, bytes, `sync_data`, `sync_dir`, files created).
  A short form runs in every affected check.
- Pipeline level (kyubi-collector): through the real sealing path with report by exception off
  and on, so folding and freshness (part 1) are inside the measurement. Long form nightly.

Both are Rust (rules 17). The Python stress tool stays for packages; it is not extended.

**Failure cases.** Disk full mid-run (fault storage), so intake pauses, gaps with counts, and
readings sealed + readings counted lost = readings offered. Slow `fsync` (fault delay), so the
source is slowed through the bounded queue and nothing is lost; any `Overflow` carries its
count. A kill mid-run, so recovery yields a prefix: nothing acknowledged is missing, and the
chain verifies (the existing `crash.rs` approach). Hostile: a payload over the sample limit is
refused and counted (part 2, `Refused`); a burst of 10× the rate for a stated number of
readings, so the source slows or gaps are counted, never silent loss.

**Retention tier for high-rate tags.** Raw sealing of every sample stays the rule. What changes
is how long raw is kept:

```
 tier 0  raw sealed log      every reading; kept by "N days or N GB" (retention.rs);
                             only closed segments every output has delivered, and
                             never inside the replay window (hole 75)
 tier 1  window summaries    per high-rate tag and window: count, min, max, mean, first,
                             last, lost count by cause and how, the cadence in force;
                             sealed by an engine in the derived log, citing input positions
 tier 2  raw archive         closed segments sent to a file archive output (native-parquet)
                             before they retire; its confirmation is a delivered position,
                             so nothing retires before it is archived
 evidence log                ExpectedCadence and SegmentRetired; never retires
```

**What retirement must not delete.** Part 1 needs the cadences after restart; tier-1 summaries
need the cadence and the gap counts they were built from. Chosen: **keep them outside the
retiring log**, not re-seal them into a snapshot before each retirement.
- `ExpectedCadence` and `SegmentRetired` go to the new evidence log, which retention never
  touches. It is small: one cadence record per tag per change, one retired record per segment.
- Summaries live in the derived log, under their own longer rule, never the raw log's. Each
  summary copies the cadence value in force and cites its `ExpectedCadence` record, and copies
  the lost counts of the gaps in its window, so a summary stands alone when its raw segment is
  gone.
- Why not a snapshot: re-sealing before every retirement puts more writing inside deletion (the
  most dangerous path in the log), needs a rule for a crash between snapshot and delete, and
  costs work in proportion to every tag at each retirement, which breaks "only what changes".
  Keeping the records out of the raw log costs one new log and nothing at retirement time.
- Guard: log kinds live in code (`LogKind`, kyubi-core `log.rs`), not in `kinds.toml`, which
  lists record kinds only. So the flag lives there too: `LogKind::retires(self) -> bool`, a
  `const fn` beside `as_str`, false only for `Evidence`. The retention planner takes the log's
  kind and refuses to plan when `retires()` is false; a test plans for every `LogKind` and
  checks only `Evidence` is refused.

Proof across retirement: before a segment is removed, `SegmentRetired` is sealed in the
evidence log with its first and last id, last hash, record count and the archive's receipt. The
chain check already starts from the first kept record (`kept.rs`, `Check::Holds { from }`), so
the proof is: summaries cite positions, positions are inside retired segments, and the retired
segments' heads are sealed in a log that is never removed. Summaries are derived records, like
rule results: raw values are never changed.

Build split: the counted test is hole 34. The retention tier is built after hole 75 as its own
hole (proposed 80: evidence log, summaries engine, archive before retire, `SegmentRetired`),
because it changes deletion, which needs 75's wiring first. Part 1's `ExpectedCadence` goes in
the evidence log from the start, so 80 moves nothing.

**Where.** kyubi-wal (`testing.rs` counting storage, `tests/high_rate.rs`), kyubi-collector (the
pipeline test), `testdata/high-rate.toml`. Later (hole 80): kyubi-wal `retention.rs` wired by 75
plus the never-retires guard, a summaries engine on kyubi-engine, native-parquet as the archive
output, `SegmentRetired`.

**Why.** Hole 34's numbers stop at 20,000 points at 4,000 values a second (`stress.toml` capacity
cases). A plant's vibration or power quality tags run at hundreds of samples a second per tag.
Sealing all of them is only honest if the disk can hold them and the proof survives deleting
the oldest.

**Blast radius.** Tests only, for hole 34. Hole 80 touches deletion, so it waits for 75 and gets
its own critic.

**Downstream.** The recorded numbers feed the installer's sizing page (M2 retention, "keep N days
or N GB"). Summaries give Ask and rules a cheap long history.

**Not covered.** Rates beyond what one disk can `fsync` (the result file shows where that is on
each machine; group commit is already the writer's batch). Compression ratios on real plant data
(only the test mix). Object storage for the archive (live WAL on object storage stays forbidden;
an archive output to it is a later choice). After raw retires, `run.rs` finds no last record for
a channel quiet longer than the kept window; the `Downtime` gap then starts from the retired
segment's last time (hole 75 must cover this).

---

## Order

1. Record changes: ADR 0002 amendment, `kinds.toml` rows, `kat.py` fixtures, the evidence log,
   and `DataGapCounted` (fixes the overflow count). Small, unblocks the rest.
2. Part 1 (cadence, freshness, `Silence` per polled or heartbeat tag), which needs 1.
3. Hole 34 counted test (part 4, first half), alongside 2.
4. Part 2's `DeliveryGap`, `OutputLifecycle` and the gaps read side.
5. Part 3 exporter.
6. Hole 75, then the retention tier (proposed 80; holes 76-79 are the Git sync design's).
