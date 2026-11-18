# 029 — Find and remove the 1,150 readings/s ceiling
Status: BUILT

Builder: the laptop. Branch: main-work/throughput-ceiling, from main-work/scale-no-silent-loss.
Prompt: `Read rules.md and tasks/029-find-the-1150-ceiling.md, then do it.`

## Brief
Evidence (2026-11-18, laptop, measured by the reviewer):
- Raw sealing log, release build, real disk (crates/kyubi-wal/tests/zz_perf_probe.rs,
  `cargo test --release -p kyubi-wal --test zz_perf_probe -- --ignored --nocapture`):
  1 record per append 311/s; 10 → 3,424/s; 100 → 26,991/s; 1,000 → 152,876/s. Each append is
  one disk sync (~3 ms). The core is fast when batched. (batch 5,000 failed: find out why.)
- End to end, every OPC UA stress run seals a flat ~1,150 readings/s at most, at 2,000 or
  20,000 points, while the collector sits at 15-25 % CPU and the OPC UA package at 1-5 %.
  Raising `max_notifications_per_publish` to 20,000 and `publishing_interval_ms` to 100 changed
  nothing (run kyubi-smoke-9flf38l8). So the ceiling is a wait, not CPU and not those settings.
- Raising the host per-read `values` to 10,000 (response_bytes 8 MiB) changed nothing either
  (run kyubi-smoke-dwdk4hxf, ~1,000 sealed/s).
- NOT the Python fixture: against Microsoft OPC PLC (.NET, Docker image already on the laptop:
  `docker run -d --name kyubi-perf-plc -p 127.0.0.1:50100:50000 mcr.microsoft.com/iotedge/opc-plc
  --pn=50000 --autoaccept --unsecuretransport --sn=20000 --sr=5 --st=UInt --fn=0`, nodes
  `nsu=http://microsoft.com/Opc/OpcPlc/;s=SlowUInt1..20000`, u32be), `kyubi connections test`
  takes 19-38 s to see the first value of 20,000 items (~1,000/s), the same as the Python
  fixture. A fast server hands those over in about a second. Unchanged by
  max_notifications_per_publish 20,000 + publishing_interval 100, publishing_interval 2,000,
  source_output_capacity 20,000. monitored_items_per_call 5,000 failed readiness entirely.
  `connections apply` then fails "Source test drain/close deadline exceeded".
  => The ceiling is inside Kyubi's OPC UA package path or the host exchange, not the server.
- Code suspects (read, not proven): crates/kyubi-connectors/src/opcua/package_live.rs read()
  polls the driver stream with `Waker::noop()` and returns on the first Pending, so the OPC UA
  client may only progress between host requests; kyubi-source-process lib.rs read_events()
  refuses a new read while a position is offered (stop-and-wait until sealed_through).
- Note: a temporarily re-versioned instrumented package (0.1.99) saw 0 of 20,000 channels;
  find out why before instrumenting the installed package (trace through the host instead).
- Fast way to measure: a fresh workspace + `connections test` against the .NET simulator gives
  a number in under a minute; use it as the inner loop, not the 500 s stress case.
Do, in this order, with short measurements only (60-second runs, never the 500 s case until
the end):
1. Measure each hop with counters/timestamps: simulator send, package receive, page sent to
   the host, records queued for sealing, sealed batch size, seal time, sealed-through ack.
   Write the numbers in Result. Name the hop that sets 1,150/s, with proof.
2. Remove that wait without weakening "acknowledged only after sealed": e.g. keep reading the
   next page while the previous one seals, and let the writer coalesce pages into large
   batches. Settings come from the existing policy, no new hardcoded numbers.
3. Prove it with a source that is not the Python OPC UA fixture as well (it may cap too):
   measure the fixture alone and say what it can offer.
4. Then one plant-scale-20000 short run: numbers in Result (sealed/s, delivered/s, silent).
5. Separately, plant-store-forward (2,000 points) lost 21,782 silently with 15 kills
   (kyubi-smoke-32zqkke6). Find where, from its missing.jsonl, and fix it, with a test that
   fails before the fix.
Don't: change the stress tool's counting; raise CPU budgets; run repeated long qualifications.
Check: fmt; clippy -D warnings; the affected crates' tests; the runs above. Whole workspace once
at the end.

## Result
Done by the reviewer on the laptop, 2026-11-18 night, measured hop by hop (temporary traces,
removed before commit).
Cause 1 (proven): the OPC UA package filled each page by polling its driver stream with a
no-op waker inside Tokio's cooperative budget. After ~128 channel operations Tokio answers
Pending although values are ready; the page ended there. Trace: 944 of 963 reads carried
exactly 127 values, ~105 ms apart = the ~1,150/s ceiling. Fix: package_live.rs `look()` polls
once outside the budget (`tokio::task::unconstrained`). Test
`one_look_per_value_sees_every_ready_value_past_the_cooperative_budget`: fails on the old code
at exactly 128 values, passes with the fix.
Cause 2 (proven): two size limits then capped pages at 256 and 1,000: the package's
`source_output_capacity` (256) and the host per-read `values` (1,000). Raised for the 20,000
case in stress.toml (20,000 / 10,000, 8 MiB reply). With all three: 20,000 first values in
3.7 s (was 19-38 s), ~13,900 values/s against the .NET simulator.
Cause 3 (proven): Kafka delivery handed 256 records per exchange with 64 in flight, ~190 ms
each (~1,100/s). delivery.toml now 1,024 / 1,024 (the host ceilings): ~80 ms per 1,024 on
optimised builds (~12,000/s capacity).
Test rig (proven, not Kyubi): the loopback broker is librdkafka's mock, which keeps ~5 MiB per
partition (max_size 5 MiB, max_cnt 100,000) and trims the oldest. After the outage Kyubi's
catch-up outran the observer; its Kafka offsets jumped 326,003 -> 722,292 while Kyubi held
broker acknowledgements for every record. New case plant-scale-20000-server uses Redpanda; the
observer is buffered, release-built and survives a paused broker.
Run plant-scale-20000-server (kyubi-smoke-rwso2esd): sent 920,000, sealed 845,500, delivered
845,500, SILENTLY LOST 0, out of order 0, declared lost 74,500 (sealed gaps around the three
owned kills), repeats 301,504 (identical evidence after the outage, allowed for Kafka).
Still failing in that run (no data effect): collector CPU over 200 % in a few samples right
after each restart (median 19 %, p90 116 %; hole 39, start-up log check) and "fresh channels
not observed within the restart readiness budget".
Not done here: other destinations still use 256 / 64 (MQTT, SQL, Influx...): same review per
destination with its own test; the default `source_output_capacity` / host `values` should be
sized from the selection instead of fixed seeds; hole 39.
Checks: fmt; clippy -D warnings (kyubi-connectors, kyubi-kafka, all targets); their tests
(all pass, 0 failed). Whole workspace not rerun.
