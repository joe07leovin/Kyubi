# Telemetry: proving every reading and Kyubi's own health

Status: design, not built (2026-11-30). Replaces the rejected attempt at hole 34
(`main-work/hole-34`: a 2-second run, 8-byte payloads and a wall-clock pass mark).

Owner's principle: no AI can make up for telemetry that is missing. For every tag Kyubi must be
able to say "this is complete", or say exactly what is missing, why, and how much; and it must
say the same about itself.

Four parts, one design. Each reuses what is already on main:

| Already on main | Where | Used by |
|---|---|---|
| `DataGap` with `GapCause` (disconnected, silence, overflow, downtime, encode failure, reconfiguration, disk low) and `Lost` | kyubi-core `gap.rs`, `config/kinds.toml` `[[gap_cause]]` | 1, 2 |
| `GapRecovery` (a gap filled from source history) and the backfill of disconnected/silence gaps | kyubi-history-contract `gap_recovery.rs`, kyubi-collector `run_backfill.rs` | 1, 2 |
| Report by exception at sealing, with a heartbeat, and the `FoldedReadings` receipt | kyubi-collector `reporting/`, `config/reporting.toml`, kyubi-observation-contract | 1 |
| The profiler's per-tag pace and its "off-rate" check | kyubi-profiler `profile.rs` (`PACE_LEARN`, `Checks::rate_factor`) | 1 |
| Status snapshot: values and bytes sealed, rates, append time, backlog, held/waiting/down, storage and reserve | kyubi-adapter-contract `operations.rs`, kyubi-collector `operations.rs`, `ops_metrics.rs` | 3 |
| Host-side delivery hooks: `delivered`, `state`, `outage`, `recovered`, `set_aside` | `PublishObserver` in `operations.rs`, kyubi-sink-process `supervise.rs`, `refusal.rs` | 2, 3 |
| Alarm hand-off with collapsing and dropped count | kyubi-collector `run_alarms.rs`, kyubi-core `alarm.rs` | 1, 3 |
| Health guard engine sealing `HealthEvent` (memory, CPU, disk, lag) | kyubi-health | 3 |
| Per-source flow read side (rates, reconnects, gaps over 24 h) and the log's own account | kyubi-screen-reads `flows.rs`, `kept.rs` | 2, 3 |
| Gaps written on outputs (gap shape with cause, from, detected, lost) | kyubi-clr `output.rs` (`Shape::Gap`) | 2 |
| Injectable storage with fault injection; segment size, batch limits, compression | kyubi-wal `storage.rs`, `testing.rs`, `config.rs` | 4 |
| Retention planner (days or GB, only delivered closed segments), not wired | kyubi-wal `retention.rs` (hole 75) | 4 |

Found while checking (fix with part 2): `run_disk.rs` seals an `Overflow` gap with a `Lost`
count, but `DataGap::encode` writes the count only for `DiskLow`. In a release build the count is
silently dropped from the log; in a debug build the `debug_assert` fires at sealing. The unit
test (`run_disk.rs` around line 929) checks the in-memory gap, not the sealed one.

---

## 1. Per-tag freshness

**What.** Every tag has an expected cadence, sealed in the log. When a tag misses it, Kyubi
seals a `Silence` gap for that tag (the record that already means "connected, but nothing
arrived when something should have"), raises one collapsed alarm per source, and the screens
show the tag as stale. The next reading closes the gap, as every gap closes today.

Cadence styles (what the package declares, as data in its `policy.toml`, never code):

| Style | Meaning | Stale when |
|---|---|---|
| `polled` | Kyubi asks every N ms (N from a named setting, e.g. `poll_ms`) | no reading for N × factor + margin |
| `subscribed` | the device publishes every N ms (OPC UA publishing interval and the like) | same |
| `by_exception` | the device sends only on change (Sparkplug, deadband subscriptions) | never by time alone; only when the session says so (death, sequence gap, lost session). An optional declared `heartbeat_ms` adds a time check |
| `event` | rare by nature (alarms, counters, batch ends) | never; shown as "event", not as fresh |
| none declared | Kyubi learns it | after learning, as `polled`; if the intervals are irregular, the tag is "not watched" and counted as such |

Sparkplug and other by-exception sources: a quiet tag on a live session is unchanged, not stale.
Death and sequence gaps already become `Disconnected` gaps in the adapter
(`native-mqtt-in/src/sparkplug_in.rs`); nothing new is needed there. Kyubi's own deadband
folding (`reporting.toml`) must not make a tag look stale: freshness watches **arrival before
folding**, so a folded reading resets the deadline just as a sealed one does.

Learned and then sealed: a tag with no declared cadence is learned from its first readings (the
running mean and spread of the interval; the profiler's pace maths, moved into one shared small
type rather than copied). Once the spread is inside a set limit for a set number of readings,
the collector seals an `ExpectedCadence` record (channel, style, interval, tolerance, declared or
learned). From then on the sealed value is the rule; it is never relearned silently. A person
can change it on the tag's screen, which seals a new record. A declared cadence is sealed the
same way when the source opens, so the log alone says what "complete" meant at any time.

**Where.**
- kyubi-core: new kind `ExpectedCadence` (row in `config/kinds.toml`, owner kyubi-core beside
  `DataGap`).
- kyubi-adapter-contract: a `cadence` table in the package policy (style plus the setting that
  holds the interval); validated with the other policy limits.
- kyubi-collector: new `freshness.rs` at the sealing boundary, next to `reporting/` (the one place
  that seals per-channel raw gaps and already holds per-channel state). Fed after a batch is
  durable, like the reporting folder. Restart: rebuilt from the sealed `ExpectedCadence` records
  and the last record per channel, which `run.rs` already finds for `Downtime` gaps.
- kyubi-profiler: the pace maths moved into a small shared type both use.
- `config/reporting.toml`: a `[freshness]` table (factor, margin, learn readings, spread limit);
  the watched-tag bound reuses `limits.points`.
- Screens: `ReadingView.gap` already shows a tag whose latest record is a gap; add the cadence
  and style to the tag view (kyubi-engine-api `views.rs`) and a per-source count of stale and
  not-watched tags to `SourceView`. Today `ScreenSettings.stale_after_ms` is one number for every
  source; it stays only as the fallback for a tag with no sealed cadence.

**Cost (only what changes).** Deadlines sit in a timer wheel keyed by due time. A reading only
moves its own tag's deadline (O(1), the old slot entry is skipped lazily when it comes due). A
tick looks only at the slot that is due. Nothing walks all tags. Memory is fixed per watched tag.

**Why.** Today `Silence` is raised only for a whole source (OPC UA dead session, FINS, IEC 104).
A single tag that stops updating on a live connection is invisible: the profiler's off-rate
check fires only when the late reading finally arrives. Using `Silence` per tag reuses the gap
views, the outputs' gap shape and the backfill: an OPC UA tag with history is filled
automatically.

**Blast radius.** New `Silence` gaps appear on live tags, so outputs that send gaps send more
of them, and history backfill runs for them (bounded by its existing budget). A wrong factor
floods gaps: the alarm collapses per source, and the sealing cost is one gap per missed
deadline per tag, never repeated while the gap is open.

**Downstream.** Part 2 uses the sealed cadence to estimate how many readings a gap lost. Part 3
exports stale counts per source. Part 4 uses the cadence to find high-rate tags. Rules can
read stale state as a gap. Ask can answer "which tags went quiet today".

**Tests (rules 14).**
- Load: 100,000 watched tags at mixed cadences in the collector test harness; a tick's work is
  counted and must equal the number of due deadlines, not the tag count; per-reading work is a
  constant count.
- Failure: a tag stops while its source stays up, so one `Silence` gap and one alarm, and the
  next reading closes it; a source dies, so `Disconnected` gaps only, no duplicate `Silence`; a
  restart with a sealed cadence, so no relearning and no false stale in the first interval; the
  wall clock jumps forward or back, so deadlines run on the monotonic clock and nothing fires.
- Hostile: a package declaring 0 ms or a cadence beyond the stated maximum is refused at review;
  a source inventing new channel ids past `limits.points`, so the extra ones are counted as "not
  watched", never kept; a by-exception tag silent for a week on a live session, so no gap.

**Not covered.** A value that keeps arriving but is frozen (stuck sensor) is the profiler's
job, not freshness. Source clocks are not trusted for freshness (arrival time only). The
learned cadence of a tag whose rate changes with plant state (batch versus idle) will be marked
"not watched" until a person sets it.

---

## 2. Gaps as numbers

**What.** Every gap carries a number: how many readings were lost, counted where Kyubi knows,
estimated from the sealed cadence where it does not, and said to be unknown otherwise. Each one
has a cause, first and last time, and the count. They are model records like any other: they
are queryable, sent on outputs, and filled by recovery where history allows.

Causes requested and where they come from:

| Cause | Today | Change |
|---|---|---|
| disconnect | `Disconnected` gap, no count | estimated count from the cadence |
| disk full | `DiskLow` gap with a counted `Lost` | none |
| overflow | `Overflow` gap; the count is dropped at sealing (bug above) | the count is sealed |
| silence (part 1) | source-wide only | per tag, estimated count |
| refused at intake | not a gap | new cause `Refused`: the host or the language profile refused a value for this tag; counted, with the reason code |
| held output | `DestinationState::Held`, shown on screen, not sealed | new record `DeliveryGap` |
| refused at output (set aside) | counted in `refusal.rs`, not sealed as a gap | `DeliveryGap` |

Two kinds of gap, kept apart because they mean different things:
- `DataGap` (exists): the reading never reached the log. Per tag.
- `DeliveryGap` (new): the reading is in the log but did not reach one output (held, stopped,
  set aside). It names the output, the cause, the first and last log position, the record count
  and the first and last time. It is sealed when the state starts and again, closed, when it
  ends. It is per output, not per tag: a held output would otherwise cost one record per tag.
  The per-tag count is a query over the position range.

`Lost` gets a `how` field: `counted`, `estimated` (from the sealed cadence × the gap's length)
or `unknown`. An estimate is never shown as a count.

**Where.**
- kyubi-core `gap.rs`: `Lost` on every cause, through a new body version of `DataGap`. This
  follows the precedent of `GapRecovery` type 6 to type 8 (ADR 0002 amendment 8): old records
  decode as written, new ones carry the count. A new cause `Refused = 8` (enum plus a
  `[[gap_cause]]` row).
- kyubi-collector `run_disk.rs`, `run.rs` (`loss_gap`), `run_sources.rs`: seal counts.
- kyubi-sink-process `supervise.rs` and `refusal.rs`: hand a `DeliveryGap` to the sealing queue
  when held, stopped or set aside starts and ends. The hand-off is bounded and never blocks
  delivery; if it is full, the next record carries the running total, so the number is never
  lost.
- kyubi-adapter-contract: the `DeliveryGap` kind (owner beside `SetAsideSummary`).
- kyubi-screen-reads: a `gaps` read side (per tag and cause: count, lost by `how`, first and
  last, open now; per output: delivery gaps), fed by the shared follower, bounded by
  `max_channels`, counted beyond. Exposed through the front door as a view and to Ask the data
  (item 17) as a table.
- kyubi-clr `output.rs`: the gap shape gains `GapLostHow`; `DeliveryGap` becomes a shape
  outputs may declare (hole 60 already makes each output declare what it sends).

**Why.** "A gap happened" is not proof. "Tag X lost 412 readings (estimated from 1 s cadence)
between 10:02 and 10:09 because of a disconnect, of which 398 were recovered" is.

**Blast radius.** The record encoding changes (new body version and new kind). Every reader of
`DataGap` gets the new field: the log view, the outputs' gap shape, history, the screens.
Outputs whose agreement lists gap fields need a new contract version.

**Downstream.** Outputs carry loss to historians and the cloud. Rules can fire on loss above a
limit. The Decisions screen (hole 51, "accept the loss") gets the number it needs.

**Tests (rules 14).**
- Load: a held output for 1,000,000 records seals exactly two `DeliveryGap` records (open and
  close) and nothing per tag; the gaps read side at 100,000 tags stays inside its bound.
- Failure: overflow sealed and read back from the log with its count (the bug above, as a
  round-trip test); disk full then resumed; an output held, re-signed and released; an output
  that sets aside one record in a hundred, so the counts equal the set-aside store; a crash
  while a `DeliveryGap` is open, so it is closed on restart from the delivered position.
- Hostile: a package reporting a gap with an unknown cause code is refused (as today); a package
  cannot set a lost count (the host counts); counts saturate, never wrap; a refused value with a
  huge or malformed payload is counted, never stored or echoed.

**Not covered.** Values a device never produced (its own scan overrun) are invisible to Kyubi
unless the device reports them. An estimate for a `by_exception` or `event` tag is always
`unknown`.

---

## 3. Kyubi's own health, through one port

**What.** One neutral metrics set, built from what the host already observes, exported in
OpenTelemetry (OTLP metrics) or Prometheus text. The format is a profile; the transport is a
choice per connection (pull or push). The set contains:

| Metric | Today | Change |
|---|---|---|
| readings and bytes per second in, per source | `SourceStatus.received_values`, `payload_bytes`, `values_rate` | none |
| records per second out, per output | `DeliverySizes.records_per_second` | plus bytes out |
| delay: source time to receive, receive to sealed, sealed to delivered (per output) | not measured | three histograms |
| backlog per output | `FaceStatus.backlog_records` | none |
| held, waiting, down, stopped outputs | `DestinationState` | as gauges by state |
| disk free, reserve, intake paused, set aside | `StorageObservation` | none |
| restarts (source workers, output tasks, the process) | source epochs; `supervise.rs` restarts not counted | counters |
| errors | append failures, alarms raised and dropped | counts by severity; set aside per output |
| stale and not-watched tags per source (part 1); lost per cause (part 2) | none | counters |
| append latency | last and worst only | histogram |

**Where.**
- kyubi-adapter-contract `operations.rs`: `MetricSet` (name, kind counter/gauge/histogram, unit,
  attributes) and a `MetricsRead` port beside `StatusRead`. Attributes are only source, output
  and adapter ids (validated names), never tags: cardinality is bounded by configuration.
- `config/metrics.toml`: the metric names, units and descriptions as data, so the list is a
  pack's starting content, not a closed set in code.
- kyubi-collector `operations.rs` and `ops_metrics.rs`: snapshot to `MetricSet` (one pure
  function, O(sources + outputs)); histograms as fixed buckets (bounds from settings), one
  atomic add per observation. `PublishObserver` gains `delivered_delay` and `restarted`; the
  host calls them in `supervise.rs` and the delivery path, so no package changes.
- kyubi-clr: format profiles `otlp-json`, `otlp-protobuf` and `prometheus-text` over the existing
  `MetricList`. Protobuf is encoded with `prost` (already in the lock file) from the published
  OTLP proto files (Apache-2.0); no OpenTelemetry SDK is added.
- Transports:
  - pull: `GET /metrics` on the front door (kyubi-front-door), behind sign-in or a scoped
    read token, through the existing limiter.
  - push: OTLP over HTTP to a URL in the site settings (kyubi-http-common, credential port),
    with an interval and a bounded queue that drops the oldest and counts the drops.
  - Telemetry never blocks intake or delivery.
- What is sealed versus what is a cache: metrics are caches (as `operations.rs` says of
  snapshots). Every state change behind them is a sealed record already or by this design:
  `DataGap`, `DeliveryGap`, `SourceLifecycle`, `HealthEvent`. A dashboard can be rebuilt from
  the log; the log never depends on the exporter.

**Cost (only what changes).** Counters and histogram buckets move on events. An export reads
O(sources + outputs + buckets). Nothing is per tag; per-tag truth lives in the sealed records
and the gaps read side.

**Why.** WANT 2a3c asks for one metrics endpoint exporting the status numbers; none exists
(no Prometheus or OTLP code on main). Plant teams already run a monitoring stack. Kyubi should
show up there like any other service, in that stack's language.

**Blast radius.** A new route on the front door and an outbound connection, both off by
default. A small hook in the delivery path (one histogram add per confirmed batch).

**Downstream.** The health guard can watch the same delay histograms (a lag watch on delivery,
not only on engines). Nexo can collect every site's set over the sealed link. The warm standby
can read `up` and heartbeat age.

**Tests (rules 14).**
- Load: 256 sources and 64 outputs; an export's work is counted and is independent of the tag
  count; 1,000 scrapes a second are refused by the limiter past its budget, and intake keeps
  its rate.
- Failure: push target down, hanging or returning 500, so the queue stays bounded, drops are
  counted, the failure is logged once, and intake is unaffected; the snapshot is stale, so the
  export says so (`Freshness::Stale`), never old numbers as current.
- Hostile: an unauthenticated scrape is refused; an adapter id with characters meant to break
  the Prometheus text or a label is refused by the name grammar and escaped by the profile; an
  oversized OTLP response is cut off by the client's limit.
- Agreement: each format profile is checked against its published schema (OTLP proto decode;
  the Prometheus text parsed back).

**Not covered.** Traces and logs in OTLP (metrics only; trace ids from wire to output are hole
74). Per-tag metrics series (on purpose). Alerting rules in the monitoring stack (that is the
site's own choice).

---

## 4. High-rate proof and the retention tier (hole 34)

**What.** A load test that proves sealing at high per-tag rates by **counted work**, run long
enough to roll segments with realistic payloads. Its timing numbers are recorded, never used as
pass marks (a pass mark on a shared machine is a race, and races are faults).

Pass or fail on counts only:
- every reading is in the log exactly once, in order per tag (a per-tag sequence number in each
  payload), and replay returns the same count;
- the chain verifies from genesis across every segment;
- `fsync` count = data syncs per batch plus directory syncs per segment roll, exactly as the
  writer's design says;
- segments rolled = the bytes written divided by the configured segment size (at least three
  rolls, at the production segment size, not a shrunk one);
- disk bytes per reading = the framed record size (record plus the 80-byte envelope), or less
  with compression; computed and compared, not assumed;
- appends = batches; no batch over `max_batch_records` or `max_batch_bytes`.

Recorded, not gated: readings per second, MB per second, append latency p50, p99 and max, peak
memory, disk bytes per reading, OS, file system kind (`fs_kind.rs`), CPU count. Written to one
result file per run under the target folder and printed. A later run shows the change from the
last recorded run; it never fails on it.

Load shape, as data (`testdata/high-rate.toml`): tag count, rate per tag, a payload mix drawn
from what real sources send (8-byte numbers with source time and quality, booleans, short
text, 200 to 600-byte JSON documents like a Sparkplug-derived sample), and a total in bytes
(not seconds) so the length is set by segment rolls, not by the machine's speed.

Two levels:
- WAL level (kyubi-wal `tests/high_rate.rs`, rebuilt from the rejected branch): through a
  counting `Storage` wrapper beside the fault-injecting one in `testing.rs` (writes, bytes,
  `sync_data`, `sync_dir`, files created). A short form runs in every affected check.
- Pipeline level (kyubi-collector): through the real sealing path with report by exception off
  and on, so folding and freshness (part 1) are inside the measurement. Long form nightly.

Both are Rust (rules 17). The Python stress tool stays for packages; it is not extended.

**Failure cases.** Disk full mid-run (fault storage), so intake pauses, `DiskLow` gaps with
counts, and the totals are readings sealed + readings counted lost = readings offered. Slow
`fsync` (fault delay), so the source is slowed through the bounded queue and nothing is lost;
any `Overflow` must carry its count. A kill mid-run, so recovery yields a prefix: nothing
acknowledged is missing, and the chain verifies (the existing `crash.rs` approach). Hostile: a
payload over the sample limit is refused and counted (part 2, `Refused`); a burst of 10× the
rate for a stated time, so the source slows or gaps are counted, never silent loss.

**Retention tier for high-rate tags.** Raw sealing of every sample stays the rule. What changes
is how long raw is kept:

```
 tier 0  raw sealed log      every reading; kept by "N days or N GB" (retention.rs);
                             only closed segments every output has delivered, and
                             never inside the replay window (hole 75)
 tier 1  window summaries    per high-rate tag and window: count, min, max, mean, first,
                             last, lost count and gaps; sealed by an engine on the bus,
                             citing the input positions; kept long
 tier 2  raw archive         closed segments sent to a file archive output (Parquet)
                             before they retire; its confirmation is a delivered position,
                             so nothing retires before it is archived
```

- High-rate tag = sealed cadence (part 1) faster than a set threshold. The threshold and the
  window sizes are settings, not code.
- Proof across retirement: before a segment is removed, a `SegmentRetired` record is sealed
  with its first and last id, last hash, record count and the archive's receipt. The chain
  check already starts from the first kept record (`kept.rs`, `Check::Holds { from }`), so the
  proof is: summaries cite positions, positions are inside retired segments, and the retired
  segments' heads are sealed.
- Summaries are derived records, like rule results: raw values are never changed.

Build split: the counted test (and the encoding of the two failure cases above) is hole 34. The
retention tier is built after hole 75 as its own hole (proposed 76: summaries engine, archive
before retire, `SegmentRetired`), because it changes deletion, which needs 75's wiring first.

**Where.** kyubi-wal (`testing.rs` counting storage, `tests/high_rate.rs`), kyubi-collector (the
pipeline test), `testdata/high-rate.toml`. Later (hole 76): kyubi-wal `retention.rs` wired by
75, a summaries engine on kyubi-engine, kyubi-parquet as the archive output, a `SegmentRetired`
kind.

**Why.** Hole 34's numbers stop at 20,000 points at 4,000 values a second (`stress.toml` capacity
cases). A plant's vibration or power quality tags run at hundreds of samples a second per tag.
Sealing all of them is only honest if the disk can hold them and the proof survives deleting
the oldest.

**Blast radius.** Tests only, for hole 34. Hole 76 touches deletion: the most dangerous change in
the log, so it waits for 75 and gets its own critic.

**Downstream.** The recorded numbers feed the sizing page of the installer (M2 retention, "keep
N days or N GB"). Summaries give Ask and rules a cheap long history.

**Not covered.** Rates beyond what one disk can `fsync` (the result file shows where that is on
each machine; group commit is already the writer's batch). Compression ratios on real plant data
(only the test mix). Object storage for the archive (live WAL on object storage stays forbidden;
an archive output to it is a later choice).

---

## Order

1. Part 2's overflow count fix and the `DataGap` body version (small, unblocks the rest).
2. Part 1 (cadence, freshness, `Silence` per tag), which needs 1 for estimated counts.
3. Hole 34 counted test (part 4, first half), alongside 2.
4. Part 2's `DeliveryGap` and the gaps read side.
5. Part 3 exporter.
6. Hole 75, then the retention tier (proposed 76).
