# 026 — Stress tool, stage one: store and forward on a bad day
Status: DONE

Do this before the REDO of 024.

## Brief
Goal: WANT 2a3b2. One tool, the same for every package, proves that under load, through an
outage and a kill, every reading that went in arrives once and in order (store and forward),
and writes down what Kyubi used. It is the safety net for moving the engine out of the CLI.
Covers: one source and one destination at a time, against the package's simulator and, where
a Docker case exists, its real server. Does not cover: many sources and destinations
together (stage two), hostile input (next task), real PLCs, the cloud copy.
Build on: tools/repeat-load.py and its load workers (025), tools/smoke/run.py and each
package's smoke.toml, the shared outage contract, `kyubi verify`, operations.json for
backlog. Nothing new beside them; no test code in any package.
Change:
1. A stress case is data in the package's smoke.toml (or beside it): which source, which
   destination, rate, how long, when to stop the destination, when to kill Kyubi.
2. The run, the same for every case:
   load: the simulator changes thousands of points fast for the stated time;
   outage: the destination is stopped while readings keep arriving, then started;
   kill: Kyubi is killed during the outage and during catch-up, then started;
   count: what the simulator sent == what the log holds == what the destination holds, per
   channel, in order, none doubled; `kyubi verify` passes.
   A destination that can only say "at least once" declares it in data and the tool then
   checks "none lost, repeats only of the declared kind".
3. Measured and written to one result file per case: values per second kept up with, peak
   memory and CPU of Kyubi and of each package, backlog at its worst, time to catch up,
   log bytes per reading and per day at that rate.
4. A budget file (data): memory and CPU Kyubi may use at a stated rate. The run fails above it.
5. Two lengths from the same case: short (minutes) in every smoke run, long (hours) by a
   named command. The long form holds the awake lease from 025.
6. First cases: OPC UA in with Kafka out (the open position fault, tasks/024 Review item 7,
   must show as a failure here before anything is fixed: if the tool passes, the tool is
   wrong), and the template source with the template sink.
What breaks:
- load: rate above what the pair keeps up with: backlog grows, nothing lost, the result says
  the rate it sustained.
- far side: destination down for the whole short run; down then up three times.
- kill: at a random moment in each phase, five times; counts still match.
- the tool itself: a simulator that sends fewer than it claims, a destination that drops one
  record on purpose (a test double): the tool reports the loss. A tool that cannot fail is REDO.
- a month of running: result and evidence folders are trimmed by the existing size limit.
Settings, not code: rates, durations, moments, budgets, which cases are short or long.
Also, from the reviews of 2026-11-15:
- Ports: the harness gives each simulator a port for its own protocol (UDP for UDP), and a
  port Windows has reserved is never handed out (known hole 36: BACnet failed on WinError 10013).
- Rename the evidence folder setting from task 025 (../025-evidence) to a neutral name.
- The laptop has 16 GB: the long form runs with RUST_TEST_THREADS=2 and checks free memory
  before it starts; a run killed for low memory is reported, never restarted by itself.
- Real servers are named and pinned in data; a substitute product (Redpanda for Kafka) is
  stated with its reason.
Borrow, do not build (owner 2026-11-16): network faults between Kyubi and a destination
(latency, a dropped or half-open connection, a slow link, an outage) come from Toxiproxy
(MIT, Windows and Linux binaries, version and checksum pinned in data); stops, pauses and
kills come from Docker and the process tools already used; machines from the existing
simulators. The only new code is the case data, the orchestration and the counting
(sent == sealed == delivered, in order, none doubled). No proxy, load generator or fault
injector of our own.
Don't: fix the Kafka fault here (it is on a lane); add retries or longer limits to make a
case pass; put a protocol name in the tool; touch tools/local-demo.ps1 or data/.
Check:
- fmt, clippy -D warnings and tests for anything touched; the adapter-agnostic guard.
- `python tools/smoke/run.py` short form includes the two cases; Docker stays optional.
- Result table per case: sent, in log, at destination, lost, doubled, out of order, rate,
  memory, CPU, catch-up time, bytes per reading.
- Tutorial: docs/tutorials/026-stress.md, how to run a case and read its result.

## Result
Commit: this task commit; submitted for review, not a claim that the runtime qualifies at every load.
Changed: data-declared stress runner reuses smoke/repeat workers, Toxiproxy and owned cleanup; owner-approved bounded passive sent witnesses share one format; UDP port allocation fixed.
Scoped gates PASS: fmt; affected source all-target Clippy and consumer-example Clippy (-D warnings); source tests 6; adapter guard 1; Python 62 (one Docker-cleanup fixture excluded) + outgoing-witness tests 2.
Integration PASS: unchanged real-broker and BACnet smoke, short/deep; WAL verify in completed stress runs. Table memory/CPU = collector peaks; package/tree peaks and bytes/day are in JSON.
| Case | Sent / sealed / delivered unique (raw) | Lost / repeats (all records) / reordered | Values/s | MiB / CPU% | Catch-up s | Bytes/value | Verdict |
|---|---|---|---|---|---|---|---|---|
| Template, three outages/15 kills | 1358 / 1358 / 1358 (1367) | 0 / 17 / 0 | 6.97 | 24.89 / 265.96 | 2.46 | 373.42 | FAIL CPU budget |
| Template, whole-run outage/5 kills | 1622 / 1622 / 1622 (1622) | 0 / 0 / 0 | 7.98 | 25.31 / 248.93 | 17.59 | 369.03 | FAIL CPU budget |
| Real broker, one point/15 kills | 863 / 845 / 845 (845) | 18 / 0 / 0 | 3.96 | 25.55 / 119.32 | 1.83 | 241.47 | FAIL before-seal loss |
| Many-point pair, 2000 points | Not measured: connection readiness timed out before collection | — | — | — | — | — | FAIL setup; cause unconfirmed |
| Template under existing CPU/disk pressure, 15 kills | 1030 / 1030 / 1030 (1136) | 0 / 212 / 0 | 4.98 | 24.53 / 157.58 | 11.19 | 375.47 | PASS; identical declared repeats |
Tool negatives PASS: dishonest sent claims, one dropped receipt, order/changed-repeat/injection/bounds, low-memory refusal, documented lagging position; tutorial: docs/tutorials/026-stress.md.
Evidence: ../kyubi-evidence/026/index.json links bounded results, policies, logs and raw runs; actual old Kafka position fault NOT reproduced on current main, no cause or product fix claimed.
Limits: hours-long and non-Windows runs not completed; 2000-point load not qualified; no real PLC, many-pair, hostile-input system or cloud qualification (outside stage one); budgets/deadlines were not relaxed to pass.

## Review
Verdict: DONE (2026-11-16). The tool does its job: it counts what the machine sent, what
Kyubi sealed and what arrived, and it fails when it should (its own negative cases pass).
Ran by me on the laptop, exactly as the tutorial says: template-store-forward short:
sent 1,321 = sealed 1,321 = delivered 1,321, 0 lost, 0 out of order, 18 identical repeats,
FAIL on the CPU budget, as in Result. Read the evidence of the other cases.
Done means: 1 yes (the tool's tests and my run); 2 yes for a test tool (its own negatives,
real broker, kills, outages); 3 yes; 4 yes (Toxiproxy, psutil pinned; no tool of our own);
5 yes (evidence trimmed by the existing limit); 6 below; 7 yes.
What the tool found (each now a known hole, not a fault of this task):
- 37: OPC UA to Kafka with 15 kills: 18 of 863 readings never sealed. The log holds 16 gap
  records, one per restart, so the loss looks declared, not silent. The tool does not yet
  tell "inside a sealed gap" from "silent loss"; until it does, every such case reads FAIL.
- 38: 2,000 OPC UA points: Kyubi does not become ready within its 90 s readiness limit.
- 39: the collector peaks at 250 % CPU (budget 200 %) around restarts; likely the start-up
  check of the whole log (hole 23).
- 40: about 370 bytes per reading in the log: at 5,000 readings a second that is roughly
  160 GB a day. Log compression and trimming (hole 5) is not optional.
Does not cover: hours-long runs, non-Windows, many pairs at once, hostile input, real PLCs.
