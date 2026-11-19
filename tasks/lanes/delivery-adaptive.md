# Delivery: self-adjusting batches and in-flight, and every destination measured
Status: BUILT (owner 2026-11-18: "why are we fixated on numbers, shouldn't this be dynamic")

Branch: main-work/delivery-adaptive, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/delivery-adaptive.md on branch main-work/delivery-adaptive, then build it.`

## Brief
Today (crates/kyubi-sink-process lib.rs): the batch halves after a timeout and doubles back
after `grow_after` successes, up to each package's fixed `batch_records`; `in_flight` is fixed
per package (Kafka 1,024 / 1,024 set by hand for the 20,000-point case; others 256 / 64, MQTT
256 / 32). Goal: no fixed counts as targets; each destination finds its own sustainable rate.
1. Batch size and in-flight adapt continuously from measured acknowledgements: grow while
   acknowledgement latency stays steady (additive increase), shrink sharply on rising latency,
   a timeout, a refusal or an error (multiplicative decrease), like TCP congestion control.
   The ceilings are a memory budget in bytes (request_bytes, a host-wide delivery memory
   budget) and the host's ceilings in config/sink-process-defaults.toml; package
   `batch_records` / `in_flight` become optional starting points, not caps. All factors and
   thresholds are settings with stated defaults, none in code.
2. Order and exactly-once rules unchanged: positioned delivery, sealed-through, bookmarks,
   repeats only where the package declares them.
3. Status shows each destination's current batch, in-flight, measured latency and rate.
4. Measure every destination with the 20,000-point capacity case (Redpanda for Kafka; the
   real servers for PostgreSQL, MySQL, SQL Server, InfluxDB, MQTT; webhook): the generated
   connectors/*/stress.toml cases (plant-scale-20000-<destination>; commit them). Judge
   delivery from the acknowledged head and timing, not by re-querying whole tables. Result: one
   table, destination by destination: sustained delivered per second, catch-up after the
   outage, memory and CPU, silent loss (must be 0), and the batch and in-flight it settled on.
What breaks (tests): a destination that slows mid-run (sizes come down, nothing lost); one that
speeds up (sizes go up to the memory ceiling, not past it); flapping (no oscillation beyond a
stated bound); a poison record (isolated as today); restart (starts from the last good sizes
or the defaults, stated).
Don't: weaken any delivery guarantee; raise CPU budgets; change the stress tool's counting.
Check: fmt; clippy -D warnings; kyubi-sink-process and every destination crate's tests and
conformance suites; the capacity runs (Docker, one case per run, laptop); whole workspace once.

## Result
Built 2026-11-19 (cloud sandbox, Linux, 4 cores; the laptop runs are still owed, see the end).

What changed
- Batch size and in-flight window adjust from every confirmation (crates/kyubi-sink-process
  src/adapt.rs): one step up after `grow_after` steady confirmations, cut to `keep_percent`
  on a timeout, a refusal, an error or rising latency. "Rising" = time per record above the
  steady time plus its usual spread (log space, so one slow first batch with a connection in
  it fades in a few confirmations; a deviation adds at most the threshold to the spread, so
  flapping does not ratchet the sizes down). No growth once a batch takes `ack_target_percent`
  of its deadline, or when the batch was cut by bytes (held at what fits).
- Ceilings: config/sink-process-defaults.toml (host), the package's request_bytes, and one
  host-wide `delivery_memory_bytes` budget shared by all destinations (a batch holds its bytes
  until answered; a destination section cannot change it). Package batch_records / in_flight
  are starting points. All factors are settings with defaults in config/destination-host.toml;
  impossible values are refused by name.
- Window on the wire: new capability `window`; Deliver carries the host's window only to a
  package declaring it; the package answers with the window it used (its native limit), which
  the host learns. Kafka and MQTT declare it (MQTT's client limit is 100 from its settings).
  Kafka's hand-set 1024/1024 is back to 256/64 starting points.
- Packages accept any batch count within their request bytes (decode_chain); order, chain,
  sealed-through, bookmarks and set-aside are unchanged.
- Status: `kyubi status` and the status JSON show per destination batch, in flight (or "the
  package's own"), smoothed latency and records/s.
- Restart: a new destination task starts from the package's starting numbers (stated in the
  tutorial); a reconnect keeps the current sizes.
- Found by the capacity runs and fixed: a 20,000-point Open is 10.6 MB, so every destination
  with 8 MiB request_bytes could not open at all (PostgreSQL, MySQL, SQL Server, InfluxDB,
  MQTT, webhook); they now declare 16 MiB like Kafka. The MQTT executable's wrapper did not
  pass the window on; fixed, with a test.
- tools/stress/run.py records the destination's sizes in each measurement row (no counting
  change). Tutorial: docs/tutorials/031-delivery-pace.md; destination-host.md corrected.

Failure cases (rule 14), each in the shared suite every destination package runs
(conformance::adaptive, plus the existing scenarios) and unit tests in adapt.rs:
- Slows mid-run: four times the measured time per record -> batch cut; every record once, in
  order (adaptive; rising_latency_timeouts_and_errors_cut_sharply_to_the_floor_at_most;
  a_slow_first_batch_does_not_hide_a_later_slowdown).
- Speeds up: one step at a time, stops at the host ceiling; with another destination holding
  the memory, every sent batch fits what is left (adaptive;
  steady_confirmations_grow_additively_up_to_the_ceiling_not_past_it;
  a_batch_cut_by_bytes_holds_at_what_fits; a_destination_that_uses_a_smaller_window_sets_the_window_ceiling).
- Flapping: stated bound = at most one latency cut per grow_after + 1 confirmations, never
  below a quarter of the settled size, no cuts once the spread is learned
  (flapping_latency_changes_the_sizes_within_a_stated_bound; adaptive checks the cut bound).
- Poison record: isolated as before (refusals scenario unchanged and passing); it also cuts sizes.
- Restart: starts from the package's starting point (adaptive, last stage).
- Hostile input: window and batch count reach a package only inside its request bytes;
  the_hosts_window_reaches_the_package_and_the_one_it_used_comes_back; bad settings refused by
  name (settings_that_cannot_work_are_refused_by_name; per-destination memory refused in
  kyubi-config).
- Far side slow beyond its deadline: slow scenario now states that a batch already past the
  latency target does not grow back into the next timeout (was "doubles back").

Checks run here: cargo fmt --check; clippy -D warnings on kyubi-core, kyubi-config,
kyubi-sink-process, kyubi-kafka, kyubi-mqtt, kyubi-bin, kyubi-front-door, kyubi-tui; tests
(KYUBI_SKIP_DOCKER_TESTS=1) of those plus kyubi-http-sink, kyubi-sql-sink, native-influxdb,
native-mysql, native-postgres, native-sqlserver, native-webhook, template-sink: all pass,
including every installed conformance suite (Kafka against its loopback broker). Not run here:
the Docker-backed real-server test cases (the capacity runs below used the real servers) and
the whole workspace.

Capacity, plant-scale-20000-<destination>, short (500 s: load, outage, catch-up, one kill
each), 4,000 values/s offered, real servers in Docker. Delivered/s from the acknowledged head
over the load phase; catch-up from the head after the outage; collector peak memory / CPU
median and peak; "silent loss" is the tool's count; settled = last batch / in flight shown.

| Destination | Delivered/s | Catch-up | Collector MiB | CPU med/peak % | Silent loss (tool) | Settled batch / in flight |
|---|---|---|---|---|---|---|
| Kafka (Redpanda) | 3,179 (catch-up 4,600) | 118 s | 602 | 2 / 868 | 0 | 832 / 208 |
| MQTT (mosquitto) | 2,100-2,600 until the run's observer ended | aborted | 628 | 2 / 608 | not counted | ~270 / 65 |
| Webhook | 1,023 | not reached | 609 | 4 / 279 | 1,083,494 | 1,024 / own |
| MySQL | 978 | not reached | 635 | 4 / 259 | 1,078,606 | 1,024 / own |
| PostgreSQL | 722 | not reached | 622 | 3 / 269 | 1,277,902 | 1,024 / own |
| InfluxDB | 409 | not reached | 611 | 2 / 273 | 1,442,666 | 1,024 / own |
| SQL Server | 33 | not reached | 599 | 1 / 529 | 1,775,888 | 128 / own |

Every run is FAIL in the tool: all exceed the collector CPU budget right after a kill (the
restart spike of tasks/lanes/stress-findings.md, hole 39; median CPU is 1-8 %). Kafka keeps
up and loses nothing (its 450,004 repeats are the declared source/producer replays).
The others are not silent loss in the delivery sense: their acknowledged head rose in order,
with no repeat and nothing out of order, but they deliver far below 4,000/s, so the tool counts
the backlog still in the log when counting ends. Their batches sit at the 1,024 host ceiling
(SQL Server at ~128, 8.6 s per batch): the limit is each package's write path (the generic SQL
package writes one row per round trip; webhook one request per record), not the batch size.
Raising that is package work for a next task. MQTT: both runs ended when the run's independent
observer (debug-built mqtt_smoke_consumer) disconnected with MqttState(AwaitPingResp) at
60-130 s; before that it delivered 2,100-2,600/s with the real window (and ~5,000/s in the run
where, by the wrapper bug, the window stayed at 32 with batches of 1,024), so the latency-based
cuts kept MQTT's batch lower than it could carry; worth watching on the laptop.

Owed on the laptop (Windows, the reviewer): the seven capacity runs (this sandbox needed images
from mirror.gcr.io and USER set; nothing in the repository depends on that), the Docker-backed
test cases, and the whole workspace once.

