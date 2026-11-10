# ADR 0013: M2b Hardening

> **Current reading (2026-11-08):** As-built fault/soak history exists with bounded-stop
> refinement. Past runs do not qualify current HEAD or every platform/hardware combination;
> scoped regression and release evidence remain separate.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-10-30
- **Milestone:** M2b (after M2, before M3)

## Context

M2 (v0.2.0-m2) proved the OPC UA source against `opc-plc`: readings land in
the log, every outage tested so far is a gap, and the read-only rule holds
on the wire (ADR 0008). Three things are not yet shown:

- **A dead session is noticed slowly.** With the defaults and a 1 s
  publishing interval, a session that stays open but carries nothing goes
  unnoticed for about a minute: two stall windows, then deleting the old
  subscription (up to `close_ms`, 30 s) on a session that cannot answer,
  then creating a new one (ADR 0008, "As built", step 13).
- **Integrity end to end.** Tests check gaps per outage, not that every
  value the server produced is in the log exactly once, in order, with
  gaps exactly where values are missing.
- **A real PLC.** `opc-plc` is a simulator; a site runs a PLC runtime
  with users, certificates and encryption.

## Decision

### Dead session

- A session found dead is **dropped without the `close_ms` delete**: no
  `DeleteSubscriptions` or `CloseSession` is sent to a server that cannot
  answer. `Disconnected` gaps start from each channel's last reading, as
  now.
- A dead session is **detected within 15 s by default** (configurable),
  independent of the publishing interval, from the session's keep-alive
  and the stall watchdog together. Tested with the black-hole proxy (M2
  step 13): detection and replacement inside the bound.

### Sawtooth integrity test

A **sawtooth** signal (a counter that rises by one per sample and wraps)
is read Source → WAL → replay. Because each value is predictable from the
one before, the replayed log is checked exactly:

- each value appears **once**, **in order**;
- every missing value lies inside a `DataGap` for that channel, and every
  gap covers only values that are missing: **gaps exactly where values
  are missing**, no more, no fewer;
- the hash chain verifies.

This is the oracle for every chaos and soak run below.

### Chaos

Each fault runs against the sawtooth test and must pass its checks:

| Fault | How |
|---|---|
| Network cut | Proxy refuses and resets connections |
| Silent drop | Proxy black-holes packets (as M2 step 13) |
| Server restart | Container restarted mid-run |
| Clock jump, forward and back | Kyubi host's wall clock stepped; `t_mono` keeps order, `t_wall` is recorded as received |
| Fast signal | Changes faster than the publishing interval; server-side queue overflow becomes `Overflow` gaps |
| Thousands of tags | 1000s of monitored items on one device, within `values_per_publish` and the delivery queue |
| Bad quality | Server reports `Bad`/`Uncertain`; stored with its quality, never dropped |
| Slow server | Responses delayed near and past the timeouts |
| Client certificate expiry mid-run | Kyubi's certificate expires during a session; an alarm, gaps, and recovery once renewed |

### Soak

- First **hours**, then **days**, on the sawtooth test, with chaos
  faults injected at random times.
- Checked at the end and periodically: the sawtooth oracle, no growth in
  memory, file handles or tasks beyond a bound, and the WAL's size
  matching the readings stored.

### Targets

- **CODESYS Control (soft-PLC)** as the realistic target: OPC UA server
  with users, certificates and SignAndEncrypt. A project with a sawtooth,
  a counter, a square wave, a slow trend, and read/write points (to show
  that Kyubi only reads them, ADR 0008, 0012).
- **`opc-plc` stays the CI target**; CODESYS runs locally.
- **CODESYS licence (settled 2026-10-30):** without a licence the runtime
  runs in demo mode for about 2 h, then its OPC UA server stops. So:
  - **short chaos runs** against CODESYS restart the runtime at the start
    of each session, and each run fits inside the demo window;
  - **multi-day soak runs on `opc-plc`** until a licence is bought; then
    soak moves to CODESYS too.
- Its container runtime (supported image, architecture, Docker/Podman on
  macOS and Linux) is checked in step 12 below.
- **OpenPLC** is the future **Modbus** target, with the same sawtooth test,
  when the Modbus source is built.

## Plan (M2b steps)

One step per commit, each with its tests; the per-commit gate is unchanged.

| Step | Work | Done when |
|---|---|---|
| 1 | Dead-session detection | A dead session is detected within 15 s by default (configurable) from keep-alive plus stall watchdog, and dropped without the `close_ms` delete; black-hole proxy test shows detection and replacement inside the bound |
| 2 | Sawtooth integrity checker | Replays a channel on `opc-plc`'s `StepUp` node (Source → WAL → replay) and checks: each value once, in order; gaps exactly where values are missing; hash chain verifies. Used as the oracle by every step below |
| 3 | Chaos: silent drop | Proxy black-holes packets; oracle passes |
| 4+5 | Chaos: mixed (network cut, server restart, silent drop) | A fault picked at random each cycle; oracle passes, resets allowed after a gap |
| 6 | Chaos: slow server | Responses delayed near and past the timeouts; oracle passes |
| 7 | Chaos: bad quality | `Bad`/`Uncertain` stored with their quality, never dropped; oracle passes |
| 8 | Chaos: fast signal | Changes faster than the publishing interval; server queue overflow becomes `Overflow` gaps; oracle passes |
| 9 | Chaos: thousands of tags | 1000s of monitored items on one device within `values_per_publish` and the delivery queue; oracle passes |
| 10 | Chaos: clock jump | Host wall clock stepped forward and back; `t_mono` keeps order, `t_wall` recorded as received; oracle passes |
| 11 | Chaos: client certificate expiry | Kyubi's certificate expires mid-session: alarm, gaps, recovery once renewed; oracle passes |
| 12 | CODESYS target | Container runtime checked; project with sawtooth, counter, square, slow trend, read/write points; short chaos runs (steps 3 to 11 where they apply), runtime restarted per session inside the ~2 h demo window |
| 13 | Soak | Hours, then days, on `opc-plc` with random chaos; oracle, memory, file handles, tasks and WAL size checked periodically and at the end |

## As built

### Step 1: dead session (2026-10-30)

- `timeouts.dead_session_ms`, 15 000 by default, at least 1 000.
- **Heard from** = a connect, a publish response, or a successful
  keep-alive. The session's keep-alive (a read of the server's state) runs
  every third of the bound, so the bound holds for any publishing
  interval. Failed keep-alives never close the session by themselves
  (`max_failed_keep_alive_count` 0): only the driver decides.
- While connected, nothing heard for the bound: the session is dropped
  (its event loop stopped, nothing sent), `Disconnected` gaps start from
  each channel's last reading, and a new session is set up.
- The stall watchdog is unchanged and still handles a live session whose
  subscription stops. Deleting or creating a subscription is cut short if
  the session goes dead meanwhile, so `close_ms` and `connect_ms` never
  stretch the bound.
- Test (`reconnect.rs`, `a_dead_session_is_dropped_within_15_s_without_a_delete`):
  1 s publishing, `close_ms` 30 000, black-hole proxy. Found dead between
  13 s and 15 s after the black hole; the proxy saw keep-alive reads
  swallowed and no `DeleteSubscriptions` or `CloseSession`; a new session
  reads again.

### Step 2: sawtooth integrity oracle (2026-10-30)

- **`kyubi_core::testing::sawtooth`** (feature `test-support`): pure,
  so any source's replayed log can be checked, OPC UA now, Modbus later.
  `Sawtooth { step, wrap, resets }.check(channel, (SeqId, &Record)…)`
  returns a `SawtoothReport`: values, gaps, covered jumps and the values
  missing in them, wraps, resets, and each violation with its record
  number.
- **Rules.** Record numbers rise. Between two consecutive values: equal is
  `Duplicate`; lower is `Decrease`, unless an exact wrap, or a reset after
  a gap where `Resets::AfterGap` allows it; a rise by more than one step
  needs a gap between them in the log whose `last_seen` is at or before
  the earlier value (`UncoveredJump` otherwise); a rise not a whole number
  of steps is `OffStep`; a gap between values that follow exactly is
  `GapWithoutMissingValues`. Gaps before the first value or after the last
  are only counted.
- **Every change, not the server's rate.** Sampling `StepUp` at its own
  100 ms rate lost 1 to 4 values in 200, and at 50 ms about 1 in 800,
  with no overflow: the server's sampler skips a change now and then. So
  `sampling_interval_ms = 0` is now accepted and asks for every change
  (OPC UA's "fastest practical"); with it, 5 runs of 200 values were exact.
  The oracle found every one of those losses.
- **Test** (`kyubi-bin/tests/sawtooth.rs`): `opc-plc` `StepUp`,
  sampling 0, publishing 500 ms, server queue 50, 200 values → WAL →
  reopen → replay; the chain verifies and the report is clean (0 gaps).
  Faults injected into that replayed log are each found at their record:
  a value dropped, duplicated, two swapped, ten lost (and covered once a
  gap is added), and a gap where nothing is missing. Unit tests cover
  wraps, resets, steps above one, other channels and non-integer payloads.
- The Source → WAL harness is shared by `kyubi-bin`'s end-to-end tests
  (`tests/common`), for the chaos steps.
- `Duplicate` is a fault on sawtooth channels only; elsewhere a value may
  repeat legitimately.

### Step 3: chaos, silent drop (2026-10-30)

- `kyubi-bin/tests/chaos_silent_drop.rs`, `#[ignore]`d (about 6 min
  for 10 cycles; outside the per-commit gate, as decided above). Run with
  `--ignored --nocapture`; `CHAOS_SEED` replays a run, `CHAOS_CYCLES` sets
  the count (10 by default). The seed is printed first and last.
- `StepUp` at sampling 0 → source → WAL, through the proxy. Each cycle:
  2 to 10 s up, then black-holed for 2 to 40 s (open connections never
  carry anything again, so each cycle replaces the session). Defaults
  except reconnect backoff 200 ms to 2 s.
- **Pass:** the sawtooth oracle is clean over the replayed log, with one
  covered jump per cycle; the chain verifies; each recovery is at most
  `dead_session_ms` + 5 s after the network is back; no alarms.
- **First full run** (seed 1793360208442841000, 10 cycles): dark 5.7 to
  39.5 s; dead session detected in 14.6 to 15.0 s; recovery 4.7 to 9.9 s
  (bound 20 s); 150 to 469 values missed per cycle, 3168 in all, every one
  inside a gap; 737 values, 40 gaps, 0 violations.
- Recovery after a long outage is mostly the connect attempt swallowed by
  the black hole running out its `connect_ms` (10 s) after traffic is back.

### Steps 4+5: chaos, mixed faults (2026-10-30)

- `kyubi-bin/tests/chaos_mixed.rs`, `#[ignore]`d (about 7 min for 15
  cycles), against an `opc-plc` container of its own. Each cycle: 2 to
  10 s up, then one fault picked at random: **silent drop** (black hole,
  2 to 40 s), **cut** (proxy refuses and resets, 2 to 40 s) or
  **restart** (`docker stop`, 2 to 20 s, `docker start`). Seeded as in
  step 3; 15 cycles by default.
- **Oracle:** `Resets::AfterGap`, since a restarted server starts
  `StepUp` again from 0.
- **Bounds**, from the network or server being back: silent drop
  `dead_session_ms` + 5 s; cut and restart the longest reconnect backoff
  with its jitter (3 s) + 5 s, since a refused connect fails at once.
- **Pass:** oracle clean, chain verifies, every recovery within its
  bound, no alarms. Per cycle: fault, time held, detect, recovery, values
  missed (or the reset, `before -> after`).
- **Run** (seed 1793361830955553000, 15 cycles: 6 cuts, 6 restarts, 3
  silent drops): cuts detected at once (0.0 s), restarts in 0.1 to 0.5 s,
  silent drops in 14.8 to 14.9 s; recovery 0.1 to 7.4 s; 1189 values, 41
  gaps, 9 covered jumps (1872 values missing), 6 resets, 0 violations.
  A second run (seed 1793363000070598000; 6 cuts, 4 restarts, 5 silent
  drops): recovery 0.6 to 11.1 s, 1365 values, 46 gaps, 11 covered
  jumps, 4 resets, 0 violations.
- **Found on the way** (first run, same seed):
  - A cut looked detected only after it ended (31.6 s). The test's fault,
    not Kyubi's: the gap was recorded in the same millisecond as the
    cut and the test only looked strictly after it. Fixed in the test.
  - Once, right after a restart, `StepUp` went 11 → 13 with no gap
    (record 961): the first values on a fresh server, at sampling 0, no
    overflow bit. Settled below ("Open loss"): the server's skip.
- **Nightly** (`.github/workflows/chaos.yml`): every `tests/chaos_*.rs`
  with `--ignored` and a random seed (or one given by hand), with the
  library's session events logged. On failure the seed is printed and
  put in the job summary, and the logs are uploaded (14 days).

### Open loss: settled, the server's skip (2026-10-30)

- **The wire as witness.** The test proxy now decodes every plain
  `PublishResponse` the server sends and records each value (client
  handle, value, source timestamp, status, when it passed).
- **`kyubi-bin/tests/chaos_restart.rs`** (`#[ignore]`): `StepUp` at
  sampling 0, the server stopped for 1 to 5 s and started again at
  random, 50 times by default, seeded. Every violation is compared with
  the wire for its window: never sent is the server's skip; sent but not
  in the log would be a Kyubi bug and fails the test.
- **Two runs, 100 restarts** (seed 1793363867005326000 both times; the
  timing differs):

  | Run | Values (log = wire) | Violations | Verdict |
  |---|---|---|---|
  | 1 | 2291 = 2291 | 39 → 41, about 2.7 s after a restart | never on the wire |
  | 2 | 2297 = 2297 | 1 → 3 at the container's first values; 49 → 51, about 5 s after a restart | never on the wire |

  In each case the server's source timestamps show about 200 ms between
  the two values around the skip, against its usual 100 ms. **Verdict:
  `opc-plc` skips a value now and then while it starts up; Kyubi lost
  nothing** (ADR 0008, finding 21). No Kyubi fix needed.
- **The wire decides, not a tolerance.** The oracle stays strict: every
  skip is a violation. The skips seen fall at the very first start or
  seconds after a restart, so no rule on the log alone ("one skip at the
  first value after a reset" was tried and removed, unused) would cover
  them. Instead the chaos tests that restart the server (`chaos_mixed`,
  `chaos_restart`) judge every violation against the wire, and pass only
  when each is a proven server skip; each one is still printed. Recovery
  stayed within 2.8 s of the server being back in every restart; no
  alarms.

### Step 6: chaos, slow server (2026-10-30)

- **The proxy can be slow.** `set_response_delay` holds everything the
  server sends, on open and new connections, for a fixed time before the
  client gets it: a constant latency kept in order (a timed queue), not a
  throttle. Wire values are now stamped when they reach the client, so a
  late answer that never arrives does not count as sent.
- **Found and fixed: the stall watchdog took latency for a stall.** Its
  window was 11 publishing intervals (5.5 s at 500 ms), far under the
  dead-session bound. Under a 5 to 14 s latency it recorded Silence gaps
  for values that then all arrived (gaps with nothing missing), and its
  second window recreated the subscription; at 14 s that recreation ran
  into `connect_ms` and the whole session was replaced, under the bound.
  **The stall window is now never shorter than `dead_session_ms`**
  (ADR 0008, "Gaps"). Latency under the bound is not a stall; the
  watchdog stays for a session that answers keep-alives but never
  publishes (finding 4). The connector tests changed with it: a silent
  drop is found dead with no Silence first, and a 7 s server pause is
  latency (no gap, same session and subscription).
- **`kyubi-bin/tests/chaos_slow.rs`** (`#[ignore]`, about 13 min for
  15 cycles, seeded; `CHAOS_SCRIPT` replays given cycles): delay 0.5 to
  25 s held 20 to 40 s, then a drain so cycles do not overlap.
  - **Judged by the silence the client met**, measured from the proxy's
    writes, not by the delay set: it is about the delay plus half a
    publishing interval, but a backlog or the server's limit on publish
    requests can change it. Silence under the bound minus 1 s: the
    session must be kept (no new session, no Disconnected gap). Over the
    bound plus 1 s: dropped exactly once, with Disconnected gaps.
  - **No storm:** connection attempts (each `Hello`) at most one per
    `connect_ms` plus three, and the time between them must not shrink.
  - **Recovery:** a value the server sampled after the delay ended
    (`t_origin`) is in the log within the delay plus 20 s.
  - Oracle and wire judge as in the other chaos tests; values handed to a
    session already dropped must each lie inside a jump a gap covers.
- **Run** (seed 1793368815591487000, 15 cycles):

  | Outcome | Cycles | Silence | Connection attempts | Recovery |
  |---|---|---|---|---|
  | kept | 6 (delay 1.8 to 11.7 s) | 2.4 to 12.2 s | 0 | 1.8 to 11.0 s (the backlog draining) |
  | dropped once | 9 (delay 14.6 to 24.6 s) | 15.1 to 25.1 s | 2 to 4, spaced 10.2 → 10.6 → 10.8 s | 0.9 to 9.0 s |

  4231 values, 26 gaps, 17 covered jumps, 0 violations; wire 4265, log
  4231: the 34 others were answers that reached a session already
  dropped, each inside a covered jump. A kept session under a long delay
  still loses values (18 to 133): the server, short of publish requests,
  discards past its queue of 50 and says so; each is an `Overflow` gap.
- **Earlier runs on the way** found the watchdog flaw above; a test
  error (a cycle's backlog ran into the next, so its silence was shorter
  than its delay: hence the drain and the measured silence); and two more
  `opc-plc` skips on a server running for minutes (ADR 0008, finding 21,
  corrected). So every sawtooth check against `opc-plc`, the per-commit
  one in `sawtooth.rs` included, now runs through the proxy and judges
  its violations against the wire.

### Step 7: chaos, bad quality (2026-10-30)

- **The proxy rewrites statuses.** `rewrite_statuses(seed, p)` changes
  the status of each value in a plain single-chunk `PublishResponse` with
  probability `p`, to one of: Bad (`BadCommunicationError`), Bad with the
  value removed (`BadSensorFailure`), Uncertain
  (`UncertainLastUsableValue`), or Good with the overflow bit under
  InfoType 01, 00, 10 and 11. It re-encodes the response and its chunk
  header; plain server traffic is now forwarded chunk by chunk for that.
- **`kyubi-bin/tests/chaos_quality.rs`** (`#[ignore]`, about 3 min):
  `StepUp` at sampling 0 until at least 500 values are rewritten, then,
  value by value against what the proxy rewrote (found by source
  timestamp): stored, never dropped and no gap in its place; quality class
  from the severity bits and the full status as `native`; a Bad value
  without a value stored as the null Variant in adapter-owned opaque `Bytes` (payload
  `[0x00]`, ADR 0008 "Mapping", kept by decision); an `Overflow` gap right
  before the reading exactly when the InfoType is 01 or 00 (ADR 0008,
  finding 6), none for 10 or 11.
- **Oracle:** a reading marked not Good with no value counts as present,
  at the value expected next (`valueless` in the report). A Good reading
  without an integer is still a violation.
- **Run** (seed 1793372367650725000): 503 values rewritten of 1586; 1586
  readings stored.

  | Status | Value removed | Count | Overflow gap |
  |---|---|---|---|
  | `0x80050000` Bad | no | 56 | no |
  | `0x808C0000` Bad | yes | 84 | no |
  | `0x40900000` Uncertain | no | 58 | no |
  | `0x00000480` Good, overflow, InfoType 01 | no | 67 | yes |
  | `0x00000080` Good, overflow, InfoType 00 | no | 84 | yes |
  | `0x00000880` Good, overflow, InfoType 10 | no | 82 | no |
  | `0x00000C80` Good, overflow, InfoType 11 | no | 72 | no |

  151 Overflow gaps, exactly the 67 + 84 asked for; no other gap. The
  oracle's only violations are those 151 gaps, each with nothing missing
  (the overflow bit claimed a loss that did not happen); the wire judge
  finds no skip and no loss. Run again on the code as committed (seed
  1793376070643795000): 507 of 1671 rewritten, 1671 stored, 170 Overflow
  gaps (84 + 86 asked for), 57 without a value, the same verdicts.

### Follow-ups to step 6 (2026-10-30)

- **Late values are counted.** A session dropped as dead is read on the
  side for up to `timeouts.close` (its library still sends its own publish
  requests; we ask nothing), and the values in it that the server sampled
  before the drop are counted and discarded: its gaps cover them. A
  warning per drop, and `OpcUaSource::late_values_discarded()` for the
  metrics endpoint (M4b). In `chaos_slow`, 95 to 130 per drop with delays
  of 15 to 25 s. The proxy's count of values handed to a dropped session
  is higher: it includes values sampled after the drop, which the new
  session or the gaps account for.
- **More publish requests in flight: parked** (branch
  `wip/publish-pump`). Kept cycles under a long delay lose values because
  the library keeps two requests in flight until a keep-alive has
  measured the latency (ADR 0008, finding 22). A pump with
  `trigger_publish_now()` (a `publish_requests` setting, by default enough
  for a latency up to `dead_session_ms`) was tried in three forms, on the
  step 6 seed:

  | Form | Kept-cycle losses | Library spin (debug lines) |
  |---|---|---|
  | none (before) | 18 to 133 in 4 of 6 kept cycles | none |
  | replace each answer | 0 | 448 000 |
  | stop after the first refusal | 133 and 77 | 7 000 to 19 000 |
  | pause until the next answer, 50 ms apart | 16 to 120 (target fell to 2) | 90 000 |

  `opc-plc` refuses past about 20 to 29 requests, and after a refusal the
  library spins on any trigger it has not yet seen until its next answer,
  which under latency is seconds away. Worth doing only with that fixed
  upstream (or patched), or by sizing `queue_size` for the latency
  instead (`dead_session_ms / sampling interval` values per item).
- **Chosen: the server queue sized for the latency, automatically.** A
  channel's `queue_size`, left out, is `dead_session_ms` over its sampling
  interval, at most 200 (sampling 0: 200): the server then holds a late
  answer's values until requests come, and discards nothing within the
  bound. A configured value stays, with a startup warning if below that; a
  server keeping fewer than asked, or revising the sampling so the queue no
  longer covers the bound, is warned about when the item is created. The
  library is untouched: no triggers, no refusals, no spin.
  `chaos_slow` on the step 6 seed:

  | | Kept-cycle losses | Library spin | Violations |
  |---|---|---|---|
  | queue 50 (before) | 18 to 133 in 4 of 6 kept cycles | none | 0 |
  | queue sized to the bound (200) | **0 in all 6** | none | 0 |

  Dropped cycles as before (9, each dropped once). The pump stays parked
  on `wip/publish-pump`.

### Step 8: chaos, fast signal (2026-10-30)

- **`kyubi-bin/tests/chaos_fast.rs`** (`#[ignore]`, about 10 min):
  `opc-plc` with four fast nodes (`--fn=4 --vfr=10`), each a counter
  rising every 10 ms: 400 values a second, sampled on every change,
  published every 500 ms. The log is written one sealed and synced record
  at a time (the test pipeline, as in every chaos test). Two phases:
  default sizing, and a server queue of 10 against about 50 values per
  node per publish.
- **Pass:** per node, the sawtooth oracle clean and every violation
  judged against the wire; every value the client got either in the log
  or inside a gap-covered jump; only Overflow gaps; no alarms. Values the
  client got after a channel's last reading, while the session closed at
  shutdown, are counted apart: the next start's Downtime gap covers them
  (ADR 0007, from M4).
- **Run:**

  | Phase | Server queue | Delivery queue | Log sealed | Overflow gaps | Values in covered jumps | Dropped by our queue | After the last reading |
  |---|---|---|---|---|---|---|---|
  | A, default | 200 | 3200 | ~200 records/s | 101 | 8925 | 8925 | 3192 |
  | B, queue 10 | 10 | 160 | 88/s (all that came) | 484 | 19 204 | 0 | 0 |

  No server skip, no silent loss, no other gap.
- **What it shows.** In A the server kept every value, and the bottleneck
  is the log: one sync per record seals about 200 records a second here
  (macOS, APFS), half of what arrived. Back-pressure filled our delivery
  queue; what it dropped is an Overflow gap, unevenly across channels
  (whichever arrived when it was full). In B the server's own queue
  overflows and its overflow bit gives the gaps (4801 values per node in
  120 gaps each). **For M4:** the pipeline should seal what has arrived
  in batches, one sync per batch (`append` takes several records), so
  that a fast source is stored rather than recorded as Overflow.

### Shutdown tail (2026-10-30)

- **Found in step 8:** 3192 values reached the client after each
  channel's last stored reading, while the session closed at shutdown,
  with no gap after them until a next start (and none at all if there is
  none): a silent tail.
- **Fixed.** On shutdown the source closes the session, waits for its
  events to end (bounded by `timeouts.close`), hands over everything
  received, and then records a closing gap per channel from its last
  value: `Downtime` when it stopped while connected, `Disconnected` when
  it stopped while down. Every log of a channel now ends with a gap.
- **Test** (`kyubi-bin/tests/shutdown_tail.rs`, per commit): a fast
  node at 100 values a second, shut down mid-stream after 500 values;
  the log ends with the Downtime gap from the last value; every value
  the client got is in the log, in a covered jump, or after the last
  value under the closing gap; oracle and wire agree. Seven runs: 505 to
  543 values stored, 0 after the last one (the last hand-over now catches
  them), one server skip judged as such.

### Step 8 again: sealing in batches (2026-10-30)

- The test pipeline (`kyubi-bin/tests/common`) now seals through the
  WAL's `Batcher` with its defaults (1024 records, 1 MiB, 100 ms), one
  sync per batch, as the M4 pipeline will; every chaos test uses it.
- `chaos_fast` again:

  | Phase | Log sealed | Overflow gaps | Dropped by our queue | Backlog at shutdown | Other gaps |
  |---|---|---|---|---|---|
  | A, default sizing, one sync per record (before) | ~200 records/s | 101 | 8925 | 34 s | none then |
  | A, default sizing, batched | **400 records/s** (all that came) | **0** | **0** | 0 s | 4 closing Downtime |
  | B, queue 10, batched | 88/s (all that came) | 484 (the server's) | 0 | 0 s | 4 closing Downtime |

  Every value of the four 100-a-second counters is stored: 24 232 in
  60 s, 0 violations.

### Step 9: chaos, thousands of tags (2026-10-30)

- **`kyubi-bin/tests/chaos_tags.rs`** (`#[ignore]`, about 2.5 min):
  one `opc-plc` device, 5000 counters at two rates (2500 changing every
  second, 2500 every 10 s), all sampled on every change, published every
  second, through the proxy into the log (batched). Measures browse, time
  until every channel has a value, sealing rate, the process's memory;
  checks the chain, that every channel has a value, and the oracle with
  the wire judge on 50 fast and 50 slow nodes.
- **Limits found and fixed:**
  - **One `CreateMonitoredItems` for 5000 items failed** (the subscription
    was made, the items call failed), and the source retried it forever,
    making and deleting subscriptions (525 times in 5 minutes): nothing
    was ever stored. Items are now created **500 per call**
    (servers limit items per call, OPC UA `MaxMonitoredItemsPerCall`).
  - **Publish responses with every change of 5000 items** could not be
    decoded by the client (`BadDecodingError`): the connection dropped
    and was rebuilt 334 times. Subscriptions now ask for at most **1000
    notifications per publish**; the server sends the rest in the next
    responses at once.
- **Run:**

  | Measure | Result |
  |---|---|
  | browse | 10 431 variables in 3.5 s |
  | a value from every channel | 1.5 s after starting |
  | sealed | 2746 records/s, all that came (2500 + 250 a second) |
  | stored in 60 s and more | 171 175 readings (153 675 fast, 17 500 slow) |
  | memory (the whole test process) | 7 MiB at start, 47 MiB subscribed, 48 MiB peak |
  | stopping | 0.2 s |
  | gaps | the 5000 closing Downtime gaps only |
  | oracle, 100 nodes | 3500 values, 0 violations, 0 server skips |

- **Still a limit:** with sampling 0 the delivery queue is sized for up to
  a server queue's worth per item per publish: 4 000 000 values for 5000
  items before the server's rates are known. It grows only as needed (47
  MiB here), but under back-pressure that bound is far above what memory
  allows. To revisit with M4's batching in place: a bound from the
  sealing rate rather than from the items. The proxy did not read 5 of
  the responses (several chunks each), so the wire judge saw slightly
  less than the client; no violation needed it.

### Delivery queue memory (2026-10-30)

- **The limit above, closed.** The delivery queue now has a **device-wide
  memory cap**: `delivery_queue_max_mib`, 256 MiB by default. Each queued
  value is counted at an estimate of what it takes (its slot, plus text,
  bytes and array elements its value holds); a value that would go past
  the cap is dropped and recorded as an Overflow gap, as when the queue is
  full by count. The count bound from the server's rates stays as a
  backlog bound; memory is bounded by the cap, however many items.
- **Test** (`kyubi-bin/tests/chaos_memory.rs`, `#[ignore]`): 5000 tags
  as in step 9, a cap of 8 MiB, the consumer stalled for 60 s while
  about 165 000 values arrived. Process memory 37 MiB before the stall,
  37 MiB at its peak (no growth `ps` could see); 5000 Overflow gaps, one
  per channel; on 100 nodes, 100 covered jumps (1850 values missing),
  0 violations, judged against the wire. Unit tests: the cap across
  channels, room again once taken, text counted.

### Step 10: chaos, clock jumps (2026-10-30)

- **`kyubi-bin/tests/chaos_clock.rs`** (`#[ignore]`, about 70 s):
  `StepUp` at sampling 0 through the proxy. **Kyubi's wall clock**
  jumps through the `Clock` it is given (+1 h, then −1 h; its monotonic
  clock runs on). **The server's wall clock** jumps with libfaketime in
  its container (a local image built on the pinned `opc-plc`, only the
  real-time clock faked); the development machine's clock is never
  touched. Each reading is placed in its phase by when the proxy handed
  it over (real time).
- **Pass:** chain verifies; the oracle (each value once, in order, by
  record number) clean and judged against the wire; `t_wall` is exactly
  what Kyubi's clock said; `t_mono` never goes back; every `t_origin`
  is the server's source timestamp from the wire, as is; no gap but the
  closing one.
- **Run:**

  | Phase | Readings | `t_wall` − real | `t_origin` − real |
  |---|---|---|---|
  | both clocks right | 69 | 0.0 s | −0.3 s |
  | Kyubi +1 h | 70 | +3600.0 s | −0.2 s |
  | Kyubi −1 h | 71 | −3600.0 s | −0.2 s |
  | server +60 s | 70 | 0.0 s | +59.7 s |
  | server −60 s | 0 | – | – |
  | both right again | 0 | – | – |

  395 values, 0 violations, only the closing gap.
- **Limit of the target, not of Kyubi:** after a step of its own clock,
  `opc-plc`'s simulation stops changing values for good (`Invalid
  argument provided` in its log every second; seen with steps of an hour
  and of a minute, sometimes seconds after the first step, sometimes at
  the second). Its server runs on and answers keep-alives, so Kyubi
  rightly records no gap: no notification means no change. The backward
  server step therefore has no readings here; it is to be run against a
  server that survives clock steps (CODESYS, step 12). The test requires
  readings up to the first server step and judges later phases on what
  they have.

### Step 11: chaos, client certificate expiry (2026-10-30)

- **Kyubi enforces its own certificate's expiry**, on its wall clock,
  whatever the server does. `ReadOnlySession::connect` refuses an expired
  one (`ClientCertificateExpired`, "reported and retried", like a server
  certificate problem) and keeps the certificate it opened with. The
  driver checks it at the session's start, at its expiry, and at least
  every 60 s (a clock jump is seen): `ClientCertificateExpiring` (Warning)
  within 30 days; at the expiry `ClientCertificateExpired` (Critical), the
  session closed, `Disconnected` gaps from each channel's last reading.
  Each alarm once per certificate. Every attempt reads the certificate
  again: `cert create --replace` heals the connector without a restart.
- **`kyubi-bin/tests/chaos_cert.rs`** (`#[ignore]`, about a minute):
  `StepUp` over SignAndEncrypt on `opc-plc`, a real client certificate
  valid 20 s (test support builds any validity window), replaced 15 s
  after its expiry. Checks: both alarms once, the expired one at the
  expiry; no reading between expiry and replacement; the first gap at the
  expiry; the expiry reported once on the stream; readings back after the
  replacement; chain verifies; oracle clean. Result: **done**, `chaos_cert` passed: 134 values, 0
  violations; first gap 17 ms after the expiry; readings back 3.5 s after the
  replacement; the error reported as "client certificate expired".

### Step 13: soak on opc-plc (2026-10-31)

- Overnight run of `chaos_mixed`, seed 1793404826073866000, 1400 cycles,
  11 h. Result: **done on `opc-plc`**.

| Measure | Result |
|---|---|
| Values stored | 114,643 |
| Gaps | 3,278, covering 219,073 missing values |
| Values lost | 0 |
| Violations | 1: a server skip, wire-proven (ADR 0008, finding 21) |
| Max detection | cut 0.0 s, restart 0.2 s, silent drop 15.0 s |
| Max recovery | cut 3.3 s, restart 3.0 s, silent drop 13.3 s (bound 20 s) |

- The CODESYS soak is still pending, with step 12.

## Consequences

- A dead session costs at most about 15 s of gaps, not a minute.
- Integrity is shown by an oracle, not only by gap counts per outage.
- Chaos and soak runs take long; they run outside the per-commit gate
  (the gate keeps its current tests), on demand and on a schedule.
- Days-long soak runs stay on `opc-plc` until a CODESYS licence is bought;
  unlicensed CODESYS runs are limited to about 2 h each.

## Open questions

1. Where soak runs live (a dedicated machine, or scheduled CI).
2. Which chaos faults also become per-commit tests, at short durations.

### Bounded stop with an unreachable PLC (2026-11-02)

`close_ms` (30 s by default) historically bounded both subscription deletion
and `CloseSession`. The latter caused the 30.17 s stop in Kyubi Host soak seed
6090993610234592042 when the simulator was down. Session closing now uses
its own `timeouts.session_close_ms`: default 5000, accepted range 100..=30000.
`close_ms` retains its subscription-delete role. CloseSession and event-poller
termination share one deadline; timeout cancels the poller and drops the
session. Initial connect is cancellable by the run stop token. Source queues
are handed over before and after close, then the closing gaps are emitted;
feeders, sealing and final WAL checkpoint are not aborted to meet a timer.

Full stop budget, with concurrent devices and Kyubi Host faces:
`max(device.session_close_ms) + D + (3 * kokonoe.shutdown_timeout_ms + 1000) + S`.
`D` is time to drain all already-received events/backfill and complete the
WAL's pending appends and final checkpoint; `S` covers scheduling/alarms.
Without Kyubi Host, omit its term. For the soak's bounded three-point workload,
allow `D + S <= 5 s`: 5 s close + 10 s Kyubi Host (t=3 s) + 5 s drain = **20 s**.
This is an operational bound under responsive local storage and the stated
backlog; no finite wall-clock guarantee can also preserve all received data
under a hung disk or an arbitrarily large configured backlog. Broker failure
is bounded independently; offline publishes are attempted and acknowledgements
reported, never promised when the broker is unreachable. A hung CloseSession
cannot consume the 30 s service/delete budget or skip WAL sealing.

Docker-free tests cover a TCP peer accepting without answers, cancellable
source shutdown and sealed-tail verification, plus the close request's own
deadline and configuration boundaries. Ignored soak tests remain manual.
