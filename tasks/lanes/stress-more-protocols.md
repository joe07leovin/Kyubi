# Stress cases for more readers: MELSEC MC (polled PLC) and DNP3
Status: BUILT (Review 1 fixed; Windows sharing regression verified)

Branch: main-work/stress-more-protocols, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/stress-more-protocols.md and build it.`

## Brief
Goal: WANT 2a3b2, "the same for every package": the stress tool (task 026, tools/stress) so
far covers only OPC UA and a template pair. Add two readers that behave differently from OPC
UA: MELSEC MC (a PLC that Kyubi polls; no server-side queue) and DNP3 (events and polling).
Covers: case data and the readers' simulators only. Does not cover: the stress tool's code
(another task is changing how gaps are counted: do not edit tools/stress), the readers'
product code, Modbus (needs Java; later).
Build on: tools/stress (run.py, settings.toml, the sent-witness format in
tools/stress/ledger.schema.json and witness.py), connectors/native-kafka/stress.toml and
connectors/template-sink/stress.toml as the shape of a case, the existing simulators
connectors/native-melsec-mc/simulate.py and connectors/native-dnp3/simulate.py, the passive
witness already added to the OPC UA rehearsal (connectors/native-opcua/tests/sent_witness.py).
Change:
1. Each simulator gains the same passive, bounded, append-only sent witness (the shared
   format, not a copy of the code: reuse the existing witness module), changing nothing it
   sends or how it answers.
2. A stress.toml per reader with a short and a long form: a small point count and a large
   one (sizes are data), outages of the destination, kills of Kyubi, each with the template
   sink and with Kafka loopback as destinations.
3. The tool's own negative checks pass for these readers too: a simulator told to under-claim
   what it sent, and a dropped receipt, are caught.
What breaks (each a case or a test):
- load: the large size: values per second sustained, written in Result.
- kill: 5 kills in each phase: counts explained (sealed, declared, silent).
- far side: the PLC slow to answer, or refusing connections for a while.
- a month: the witness stays bounded.
Settings, not code: sizes, rates, durations, kills.
Don't: edit tools/stress or any reader's product code; add per-protocol code to the tool.
Check: the simulators' own tests; `python -m unittest` for anything you add; fmt/clippy if any
Rust is touched (it should not be). The cloud machine cannot run the stress cases themselves
(the log refuses overlay storage): say so; the reviewer runs them on the laptop.

## Result
Commit: this commit (Review 1 fix).
Changed: failed atomic claims replacements stay pending; checkpoints and an idle retry publish the latest count; close retries and fails plainly if still denied, retaining the pending file and closing the ledger.
Completion: the finished marker is published only after its claims publication succeeds; idle retries use the existing control interval and keep only one pending file.
Regression: the held-reader test reproduces PermissionError against the original fixture; the fixed helper defers it and publishes the exact witnessed count.
Check: witness suite, 13 tests × 50 consecutive runs, zero failures (650 tests); Windows sharing is deterministically emulated while real readers remain open, including a subprocess with an already-closed peer and no further sends.
Check: `python -m unittest test_stress` in tools/stress: 31 passed; `git diff --check`: passed. No Rust changes, so fmt/clippy not required by this brief.
Check: `cargo test --locked --no-fail-fast -p native-melsec-mc -p native-dnp3 -p native-bacnet -p native-mtconnect`: 20 passed; four refused overlay storage, listed below for laptop verification.
UnsafeStorage: `native-bacnet::conformance::installed_shared_source_contract`.
UnsafeStorage: `native-dnp3::conformance::installed_shared_source_contract`.
UnsafeStorage: `native-melsec-mc::conformance::installed_shared_source_contract`.
UnsafeStorage: `native-mtconnect::conformance::installed_shared_source_contract`.
Tutorial: docs/tutorials/stress-more-protocols.md updated to 13 tests and the final-publish failure cause; no new user command.
Load/security: existing bounded-witness, outage, replay and negative-count tests pass; added held-reader, idle retry, close retry and final refusal tests. No product data path changed.
Limits: Linux with forced Windows sharing semantics, not a native Windows run; stress cases require laptop storage. Initial sandbox denied loopback sockets; authorized local-socket runs passed. Findings 1–3 remain unchanged.

## Initial build evidence
Built: eight cases (connectors/native-melsec-mc/stress.toml, connectors/native-dnp3/stress.toml):
small (4 points, with far-side faults) and large (500 MELSEC words / 300 DNP3 points), each with
the template sink and with Kafka loopback; `--length short|long` from the tool's settings. The
simulators gain `--stress <profile>`; without it their answers are byte-identical (checked
against the previous files by replaying the same request sequences; golden-byte tests below).
No tool, reader or Rust code changed.

How: one shared `Stress` helper in the plant simulators' existing lifecycle
(crates/kyubi-plant-source/tests/fixture.py) loads the tool's own `tools/stress/witness.py`
(not a copy), writes the channel inventory and prints the declared points, follows the
start/stop/finished markers, keeps claims.json, and gates answers for declared faults. Each
simulator only reports what it has written (after `drain`, never to a closing peer); addresses
Kyubi did not select (DNP3 binary:1, MELSEC unselected words) are answered but not offered. A
repeat of an already witnessed state is `replayed`; memory is one highest generation per point
and lane. Polled MELSEC: a word is (address + generation) mod 65,536, one generation per
`period_seconds` (1 s; repeats only after ~18 h). DNP3: unchanged event/confirm model; N points
use range qualifiers and index-prefixed event qualifiers, and responses over 249 bytes are split
into numbered transport segments. At stop, MELSEC freezes its generation and finishes after
`finish_repeats` re-answers; DNP3 finishes once its last event is confirmed and offers no new
ones. A witness failure (byte cap) raises SystemExit, which stops the simulator so the run fails.

Sizes: the shipped package admits 64 points; the large cases raise `channels` by a reviewed
policy.toml replacement. The declared-address list is checked against the setup's 4,096 bytes
from the package manifest, which a runtime document cannot raise, so 1,000 points was refused
("Declared addresses: Value exceeds the input byte limit"); 500 / 300 fit (3,891 / 3,791 bytes).

Runs: the brief expected the cloud machine to refuse the log; this one has an ext4 disk, so all
eight short cases ran here (debug build, `--no-build`, USER set). Every one: claims equal
witnessed attempts, nothing lost silently or after seal, `Hash chain: OK`, 15 kills, catch-up
finished. Every one FAILS on the tool's collector CPU budget (230-283 % sampled vs 200 %), as
the template case does on the laptop. DNP3 cases also fail on order (finding 1).

| Case | sent / sealed / delivered | declared | silent | out of order | sealed values/s | catch-up s | collector CPU % |
|---|---|---|---|---|---|---|---|
| melsec-store-forward | 587 / 5,056 / 5,056 | 11 | 0 | 0 | 25.8 | 1.5 | 241 |
| melsec-store-forward-kafka | 562 / 4,876 / 4,876 | 7 | 0 | 0 | 25.2 | 2.0 | 230 |
| melsec-scale (500) | 56,753 / 194,500 / 194,500 | 2,669 | 0 | 0 | 668 | 42.5 | 283 |
| melsec-scale-kafka (500) | 55,040 / 178,500 / 178,500 | 1,591 | 0 | 0 | 787 | 27.1 | 282 |
| dnp3-store-forward | 5,004 / 5,004 / 5,004 | 0 | 0 | 8 | 25.8 | 2.1 | 244 |
| dnp3-store-forward-kafka | 4,892 / 4,896 / 4,896 | 0 | 0 | 8 | 25.3 | 2.0 | 248 |
| dnp3-scale (300) | 180,600 / 181,200 / 181,200 | 0 | 0 | 4,800 | 529 | 177.5 | 280 |
| dnp3-scale-kafka (300) | 190,200 / 190,200 / 190,200 | 0 | 0 | 6,000 | 778 | 124.2 | 281 |

(`sent` = distinct states/events; sealed is larger for MELSEC because each 100 ms poll re-seals
the current generation, counted as identical-state repeats.)

What breaks, per case:
- load: the large sizes sustained 668 / 787 (MELSEC, 500 words; template / Kafka) and 529 / 778
  (DNP3, 300 points) sealed values/s over the whole run including setup and drain; offered nominal is 5,000 / 3,000. The
  reader slows the source rather than dropping it: MELSEC asks one word per request, so a
  500-word poll takes longer than 100 ms; DNP3 template-sink catch-up took 177 s with a worst
  backlog of 180,609 records. Results for the four scale cases above.
- kill: 5 kills in load, 5 across the outages, 5 in catch-up, every case. MELSEC: answers given
  while a collector died, or during the slow window, are `declared` (every row in missing.jsonl
  is inside a sealed gap for that point); 0 silent. DNP3: events not confirmed before a kill
  are re-sent (producer_replays 4-3,000), sealed once or as identical repeats; 0 declared,
  0 silent.
- far side: small cases, 10-15 % of the run slow (500 ms per MELSEC answer, 1 s per DNP3
  answer, inside the 3 s timeout), 70-75 % every connection dropped and refused. MELSEC: slow
  answers show as declared states in gaps (D:0 37, D:1 39, D:2 40 ...); refusal: nothing was
  answered, so nothing was lost. DNP3: retained events delivered after the window. Tests:
  test_far_side_slow_then_refusing; the small runs above.
- a month: the witness keeps one generation per point and lane, and a byte cap
  (`ledger_bytes`, 512 MiB small, 4 GiB large). Measured growth: MELSEC 2.5 / 66 KB/s, DNP3
  6.2 / 131 KB/s (small / large), so the caps last ~2.5 d / ~18 h / ~1 d / ~9 h; both lengths
  fit. A month needs a larger cap (data) and that disk; at the cap the simulator stops and the
  run fails plainly, never counts a partial witness. Test: Bounded (a simulated month of
  generations: memory stays 2 entries, file under its cap, claims equal lines) and
  test_exhausted_witness_budget_stops_the_simulator.
- negative checks: test_tool_catches_an_under_claim_and_a_dropped_receipt (MELSEC) and the
  DNP3 multi-segment test feed real simulator witness rows and independently decoded answers
  into the tool's own Ledger: honest counts pass; `under_claim = 1` fails on the claim; one
  dropped receipt fails with lost_after_seal = 1.
- hostile input: no path data or commands travel was changed; the simulators' request parsing
  is unchanged (the readers' own conformance tests cover refused frames).

Findings:
1. DNP3 order after a kill: an event the outstation sent just before a kill, not yet sealed, is
   re-sent after the class 0 snapshot Kyubi reads on reconnect, so per point the destination
   gets the newer static value before the older timed event (4 points x 2 passes = 8 per kill
   that lands between send and seal). Seen in dnp3-store-forward: sealed seq 697-700 are the
   g32 events for value 132 (sent ordinals 537-540) after the g30 snapshot (541-544). Nothing
   lost. Product code was out of scope; not fixed, not hidden.
2. Large cases cannot exceed the setup's 4,096-byte declared-address list (above).
3. CPU budget, as on the laptop for the template case.

Checks run here: `python -m unittest discover -s crates/kyubi-plant-source/tests -p
"test_stress_witness.py"` (9 OK, three runs); `python -m unittest test_stress` in tools/stress
(31 OK, validates all eight cases for both lengths); `cargo test --locked -p native-melsec-mc
-p native-dnp3 -p native-bacnet -p native-mtconnect` (all pass; the four share the fixture);
the real reader binaries decode exactly the witnessed values at 60 and 1,000 points
(MELSEC 9,000/9,000 states, DNP3 2,000/2,000 with multi-segment, range and 0x28 qualifiers,
through a replaced channel bound). No Rust touched, so no fmt/clippy. Long (2 h) forms not run.
Tutorial: docs/tutorials/stress-more-protocols.md.
Does not cover: Modbus; the readers' product code; the tool's gap counting; a real PLC or
outstation; a month-long run.

## Review 1 (2026-11-17, Windows laptop, real disk, merged with main)

Good: fmt and workspace clippy pass; `cargo test --workspace` (no Docker) passes; the tool's
own tests pass (31 OK); one short MELSEC and one short DNP3 case reproduce your numbers (0
silent loss, chain OK, fail only on the CPU budget, DNP3 out-of-order as your finding 1).

1. FAULT (races are faults): `python -m unittest discover -s crates/kyubi-plant-source/tests
   -p "test_stress_witness.py"` failed in 3 of the first 4 runs on Windows
   (`test_only_measured_answers_are_witnessed_and_repeats_are_replays`,
   `test_stop_freezes_state_and_finishes_after_declared_repeats`, "condition not reached"),
   then 0 in the next 60. At a failure the claims file stayed at 22 while 24 rows were
   witnessed, for the whole 5 s wait. Likely cause, please prove or disprove: `checkpoint()`
   publishes with `pending.replace(claims)`; on Windows that raises PermissionError while a
   reader (the test's `claims()`, or the stress tool) has claims.json open, the exception
   leaves the async handler, and no later checkpoint ever publishes the right count. In a
   real run that is a false under-claim. Make publishing correct whatever a reader is doing
   (a failed publish stays pending and is published at the next checkpoint and at close; a
   final publish that cannot complete fails the run plainly, never silently), and add a test
   that holds claims.json open during checkpoints and still ends with the exact count. Run
   the witness tests 50 times in a row on Windows-like sharing (or reason in Result why your
   test covers it) with zero failures.

Your findings 1 (DNP3 order after a kill), 2 (4,096-byte declared-address list) and 3 (CPU
budget) go to the known-holes list on merge; do not fix them here.
