# Check collection and delivery at scale

Think of the sealed log as a loading dock: goods on the dock have not vanished
just because the truck is late. This check counts the simulator's sends, the
sealed readings and the destination's independent receipts. It waits for delivery
and fails if anything remains unexplained. It never changes counts to excuse a
slow destination. A real sealed gap can declare possible loss before sealing;
it cannot excuse losing a reading already sealed.

First complete the existing [rehearsal prerequisites](026-stress.md#prepare)
for the pinned measurement module, reference server and fault proxy; use the
[Windows build prerequisites](../windows.md) on a clean Windows machine.

From the repository in PowerShell, build the optimized collector for capacity
measurements. The unoptimized development build is useful for diagnosis, but its
rate and CPU measurements are not production capacity figures.

```powershell
python tools/build_setup.py -- cargo build --locked --release -p kyubi-bin
python tools/build_setup.py -- python tools/stress/run.py --case plant-scale-20000 --length short --binary target/release/kyubi.exe
```

The tool builds the existing package fixtures before measuring. The two plant
profiles select an optimized source adapter as well as the optimized collector;
development-build parsing and draining are not production capacity figures.
It creates only
owned simulators, loopback endpoints and a disposable workspace; it never uses
your connections or live log. The large case selects 20,000 channels, with one
collector kill during load, destination outage and catch-up. The smaller cases
keep their existing schedules. Sizes, intervals, restart reserves and CPU/memory
budgets are declared in the case and measurement settings.
When the declared fixture artifacts are already built, append `--no-build` to
reuse them; connection review, readiness, collection and verification still run.

Expect a `START` line naming the evidence folder, phase progress, then counts and
`PASS` or `FAIL`. The integrity target is `silently-lost=0`, `out-of-order=0`,
with a destination receipt for every sealed reading. Declared loss is shown separately. A PASS does
not mean every offered value was retained or that the aspirational ingest target
was reached. Check declared losses and resource peaks in `result.json`.
Run this short case once and record its actual result; reaching the offered
rate within budget and repeated capacity qualification are separate follow-up work.
Its rate is the whole-exercise average, including downtime and drain. For a
healthy-phase rate, `measurements.jsonl` also records the existing sealed-value
counter, phase and process instance; compare counters only within one instance.
`startup-measurements.jsonl` includes CPU while the collector boots. `starts` in
the result distinguishes the startup message from fresh sealed readings of every
required channel after each new source epoch; old readings cannot establish
restart readiness. The existing readiness deadline and resource caps still apply.

On failure, the folder is kept. Read `result.json`, `missing.jsonl`, the collector
logs and `verify.log`: a missing destination receipt is different from a reading
never sealed; both fail unless the latter has a covering sealed gap. A CPU-cap
failure stays a failure even when integrity passes. Windows atomic status-cache
replacement gets a short bounded retry only for its native sharing/access-denied
errors; permanent access faults, malformed JSON and oversized input still fail.
The simulator and loopback broker are fixtures, not qualification of a real PLC,
broker restart, physical power loss or long-term retention.
