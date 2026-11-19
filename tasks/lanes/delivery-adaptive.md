# Delivery: self-adjusting batches and in-flight, and every destination measured
Status: BRIEF (owner 2026-11-18: "why are we fixated on numbers, shouldn't this be dynamic")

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
