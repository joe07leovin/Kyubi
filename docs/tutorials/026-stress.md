# Store and forward on a bad day

This is a delivery rehearsal, like counting numbered parcels at dispatch, in a
warehouse and at the recipient. A green connection alone proves none of those counts.
Only disposable simulators and their owned processes are affected. No plant access,
credentials or existing workspace is used.

## Prepare

Use Python 3.11 or later through the existing build bootstrap. Install the development
measurement dependency into the ignored cache:

```powershell
python tools/build_setup.py -- python -m pip install --no-deps --only-binary=:all: --target .build-tools/python-modules -r tools/stress/requirements.txt
```

The template case needs the pinned Toxiproxy binary. Its download URL, destination and
SHA-256 are in `tools/stress/settings.toml`, under your OS/architecture. Download that
exact file to that destination. The runner verifies its hash before executing it; a
missing or changed binary fails with the required path and hash. Toxiproxy is an
[MIT-licensed upstream tool](https://github.com/Shopify/toxiproxy/tree/v2.13.0), not a
Kyubi proxy. Measurements use
[BSD-licensed psutil](https://github.com/giampaolo/psutil/blob/release-7.2.2/LICENSE).

PowerShell downloads from that declaration without repeating the pinned values:

```powershell
$faultTool = python tools/build_setup.py -- python tools/stress/toxiproxy.py | Select-Object -Last 1 | ConvertFrom-Json
New-Item -ItemType Directory -Force (Split-Path $faultTool.path) | Out-Null
Invoke-WebRequest $faultTool.url -OutFile $faultTool.path
if ((Get-FileHash $faultTool.path -Algorithm SHA256).Hash.ToLower() -ne $faultTool.sha256) { throw 'Fault tool checksum mismatch' }
```

The plant pair also uses `tools/batch-demo/requirements.txt`; install that existing
reference-server dependency file into the same ignored module cache on a clean machine.

## Try it

From the checkout in PowerShell:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case template-store-forward
```

The command builds only the declared source and destination, installs reviewed copies,
pauses the destination three times and kills/restarts only its own collector five times
in each main phase. It prints `START`, phase progress and then
`PASS stress template-store-forward/short; evidence ...` when counts and budgets hold.
On this laptop delivery counts matched but sampled CPU exceeded the declared two-core
limit; that correctly prints `FAIL`, with `budget_error` in the result.
A fresh state is allocated
each time. Once built, the same case through the normal smoke entry point is:

```powershell
python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-store-forward
```

To keep the destination down for the entire measured run, then recover it and count:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case template-store-forward --scenario destination-down --no-build
```

Open `result.json` in the printed folder. `in_log` and `unique_at_destination` must
agree. A gap means possible loss between the last sealed reading and the next
sealed reading of its channel, by order. Missing sent values strictly after the
last sealed value and before the next sealed value count as `declared_lost`.
The tool matches those anchors to the independent sent ledger and compares send
positions, not timestamps or the numeric size of values. `silently_lost`
(also named `lost`) and `out_of_order` must be zero. `missing.jsonl` names each absent
reading and its covering gap record, or says `silent`; `gaps_covering_no_sent` shows
gaps covering no witnessed send. Open edges extend only through the captured sent
ledger; an unwitnessed or ambiguous neighbouring value cannot excuse a loss.
Send times remain diagnostic; older witnesses without times still supply order.
If `counting_complete` is false, counts are interim evidence, not a loss qualification.
If readback lags during warm-up, the tool freezes the sealed head at the deadline
and confirms that fixed prefix within its separate counting budget. Readings sealed
later cannot rescue a source that missed the readiness deadline.
An explicitly
declared at-least-once destination may repeat identical evidence: `at_destination`
counts attempts and `destination_repeats` reports them. A changed repeat fails.
`producer_replays` counts witnessed queue retransmissions, not new generated readings.
The append-only sent witness format is `tools/stress/ledger.schema.json`; the witness
has its own byte cap. It never uses Kyubi's confirmation as its sent count.

The same result reports sampled peak memory/CPU separately for the collector and each
package, plus the whole owned runtime tree (Windows memory includes process high-water
marks). It reports maximum backlog, fenced recovery windows, actual readings/second, and WAL bytes per
reading/day. CPU uses one logical core = 100%; memory peaks have the stated sampling
interval. `verify.log` must say `Hash chain: OK`.
At the end, the existing fixture stop port ends generation while its transport stays
available; reviewed intake closure then drains already-offered data before counting.

The many-point pair and its optional real-server counterpart use the **same tool**:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case plant-store-forward --no-build
python tools/build_setup.py --docker -- python tools/stress/run.py --case plant-store-forward-server --no-build
```

The local 2,000-point profile measures for 500 seconds: observed debug restarts
take 11–13 seconds, so its data declares a 15-second restart reserve. All 15 kills
remain; the device readiness deadline is unchanged. Small-fixture defaults stay
unchanged, and the case's two-hour form retains its original duration.
The completed local run sealed and independently delivered 150,845 of 191,500
witnessed values; the remaining 40,655 were declared by ordered gaps. Silent loss,
post-seal loss and reordering were zero. The command still printed `FAIL` for the
existing collector CPU cap; the result preserves that separate resource failure.

The second command requires running Docker and the declared pinned server image.
Its case names Redpanda as a Kafka-protocol substitute; the first uses the client
library's in-memory mock cluster. A process pause preserves that mock's state and is
not proof of durable broker restart. Neither case may hide the known position fault:
if independent receipts cover the prefix but the acknowledged position does not,
the result says `position_fault` and the command fails. Other losses stay visible too.

The original many-point timeout followed a 1,000-element SDK decoder limit: the
reference server emitted 2,000–4,000 notifications in one array despite a smaller
requested response count. Case data now admits bounded bursts explicitly; neither
the per-exchange nor the host's 90-second readiness deadline is raised. The unchanged
original real-broker smoke did not reproduce the older position fault; its documented
lagging observation remains a failing regression fixture. Isolate that check with:

```powershell
python tools/build_setup.py --docker -- python tools/stress/run.py --case plant-position-regression --no-build
```

The larger scale case uses 20,000 points changing every five seconds (4,000 nominal
values/s), explicitly sized request/decoder bounds, and a grouped simulator address
space. It witnesses a hard stop during setup, starts the same candidate normally,
then measures steady collection with every selected channel required:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case plant-scale-20000 --no-build
```

`readiness.log` reports open, first-readiness and close outcomes; `commands.jsonl`
separates CLI-stage time from device readiness. The enclosing large-case CLI budget
covers separate readiness and drain deadlines; it does not enlarge either deadline.
The destination's initial neutral mapping snapshot also exceeds 8 MiB at this size;
its declared frame cap uses the existing 16 MiB host ceiling. Delivery batches keep
their separate record limit.
The 20,000-point load run and recovery of in-flight values after restart are deferred
to a separate task. Earlier large runs timed out during configuration handover;
their incomplete counts are not a loss qualification. Ordered gap coverage accounts
for possible loss without moving any clock or changing the log format.
Connection policy `readiness = "all"` preserves the existing default. An explicitly
reviewed `readiness = "any"` lets responding selected points establish a live source;
the connection test names unseen points as **not yet observed**, not ready. Runtime
activation follows the same choice, and still requires a live session and real data.

A silent loss, a resource violation or inability to start is a
failed qualification; the tool does not label these outcomes successful.

For the same workload over hours:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case template-store-forward --length long --no-build
```

Add `--pressure` to run the same case under the existing repeat runner's bounded CPU
and disk workers. Its workload comes from `tools/repeat-load.toml`; the stress policy
declares one run and its outer deadline, so this is not fifty hidden retries.

Case rates, points, witness limits, phase moments and duplicate policies are data in
`connectors/*/stress.toml`; durations, CPU/memory budgets and free-memory/disk floors
are in `tools/stress/settings.toml`. The long run holds the existing awake lease,
sets `RUST_TEST_THREADS=2`, and refuses low memory before starting. Low memory, low
disk, exhausted evidence budgets, a dead fixture or missed scheduled kills fail
visibly; nothing is automatically restarted to disguise them.

The full smoke command includes the short stress cases; selecting a named ordinary
smoke case keeps that check scoped. Docker remains optional and an unavailable declared
prerequisite prints `SKIP`, never `PASS`. Result folders share the smoke runner's
configured neutral evidence directory and its existing retention/size cleanup.
Copy evidence you need beyond retention outside the owned run folders. The named long
form and its refusal paths are implemented; a completed hours-long qualification has not
been run on this laptop in this pass.

---

## A bad day for a PLC and an outstation

Think of two kinds of post. A PLC is a notice board: Kyubi walks past every
100 ms and copies what it says, and nobody keeps old notices. A DNP3 outstation
is a registered-mail desk: it keeps each letter until Kyubi signs for it. The
same store-and-forward rehearsal now counts both: what the simulated device
actually sent, what Kyubi sealed, and what arrived at the destination, while the
destination goes down and Kyubi is killed and restarted.

Only disposable loopback simulators are used. No plant device is contacted.

### Try it

Prepare once as in the store-and-forward tutorial (`026-stress.md`, "Prepare").
Then, from the checkout in PowerShell:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case melsec-store-forward
```

It prints `START stress melsec-store-forward/short; evidence ...`, then each phase
(`load, 45s, 5 owned kills` ... `catch-up, 77.4s, 5 owned kills`), then one line
like:

```text
Counts: sent=587 sealed=5056 unique-delivered=5056 declared-lost=11 silently-lost=0 repeats=4484 out-of-order=0
```

`sent` counts distinct PLC states the simulator wrote; `sealed` is larger because
every 100 ms poll seals the current state again (`repeats`). `silently-lost` and
`out-of-order` must be `0`. `declared-lost` are states the simulator answered
while Kyubi was being killed or the PLC was slow; each is inside a sealed gap,
named in `missing.jsonl` with `"classification": "declared"`. The last line is
`PASS stress melsec-store-forward/short; ...`, or `FAIL` with
`Cause: Collector exceeds the declared memory/CPU budget` when the debug build
uses more than two cores; the counts above still hold.

The other cases are the same command with another `--case`:

| Case | Reader | Points | Destination |
|---|---|---|---|
| `melsec-store-forward`, `dnp3-store-forward` | MELSEC / DNP3 | 4 | template sink |
| `melsec-store-forward-kafka`, `dnp3-store-forward-kafka` | MELSEC / DNP3 | 4 | Kafka loopback |
| `melsec-scale`, `dnp3-scale` | MELSEC / DNP3 | 500 / 300 | template sink |
| `melsec-scale-kafka`, `dnp3-scale-kafka` | MELSEC / DNP3 | 500 / 300 | Kafka loopback |

Add `--length long` for the two-hour form. The small cases also make the device
slow (half a second per MELSEC answer, one second per DNP3 answer), then drop every
connection for a while; both windows are in the case's `faults` line. In a DNP3
result, `producer_replays` counts letters the outstation re-sent because Kyubi
had not signed for them yet: they arrive again, identical, never as new data.

The simulators' own checks, including that the tool catches a simulator that
claims fewer sends than it made and a destination that drops one receipt:

```powershell
python -m unittest discover -s crates/kyubi-plant-source/tests -p "test_stress_witness.py"
```

Expect `Ran 13 tests` and `OK`.

### When it goes wrong

- `silently-lost` above `0`: a witnessed state or letter is neither in the log
  nor inside a sealed gap. `missing.jsonl` lists each one as `"silent"`.
- `Cause: Simulator sent witness failed ...` or `A simulator exited`: the
  witness hit its byte cap (`ledger_bytes` in the case). A longer run needs a
  larger cap and the disk for it; the run is never counted on a partial witness.
- `out-of-order` above `0` on a DNP3 case after kills: an event the outstation
  sent just before a kill, not yet sealed, is re-sent after the snapshot Kyubi
  takes on reconnect, so the newer snapshot is sealed first. Nothing is lost;
  this is an open finding, and the run correctly says `FAIL`.
- `Simulator claims final publish failed`: a reader still prevents the final
  claims file replacement. The run fails; the pending count remains beside the
  claims file. Temporary sharing conflicts are retried during the run.
- A changed claim (`claimed_sent` differs from `sent_attempts`) fails the run.
- `kyubi: cannot tell who is importing: pass --by <name>`: the shell has no user
  name; set `USERNAME` (Windows) or `USER` and run again.
- On a container's overlay disk the log refuses to start; use a local disk.


---

## Check collection and delivery at scale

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
