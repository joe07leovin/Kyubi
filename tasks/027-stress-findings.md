# 027 — Two findings of the stress tool: declared loss, and 2,000 points
Status: DONE

## Brief
Goal: WANT "Never break" and 2a3b2. The stress tool's first runs (task 026, known holes 37
and 38) left two things open: it cannot tell a reading lost inside a sealed gap from silent
loss, and Kyubi does not become ready with 2,000 OPC UA points.
Covers: tools/stress, the shared readiness path, the OPC UA package only where the cause is.
Does not cover: CPU on restart (hole 39), log size (hole 40), other protocols' scale.
Build on: tools/stress (counting.py, run.py, the sent witness), the evidence of task 026 in
../kyubi-evidence/026 (position-live: 863 sent, 845 sealed, 16 gap records; many-point:
"Source test exceeded readiness deadline"), the readiness budget from task 025
(runtime.handover_timeout_ms = 90 s, checked against one exchange), OPC UA browse and
subscribe.
Change:
1. Declared loss. A reading the machine sent while Kyubi was down, whose time falls inside a
   sealed gap for that channel, counts as "declared lost", not "lost". The result shows sent,
   sealed, delivered, declared lost, silently lost; only silent loss, doubling or reordering
   fails a case. A gap that is sealed but covers nothing the machine sent is shown too.
   Re-run the OPC UA to Kafka case: every one of its 18 must be explained, or it fails.
2. 2,000 points. Find where the 90 s goes with 2,000 points (browse, one call per point,
   subscription creation, the first reading of every point, a check that waits for all), say
   it in Result with numbers, and fix it at the cause (batch the calls the protocol allows,
   do not wait for every point before declaring ready, or whatever the numbers show). If a
   budget is honestly too small for a size a person declares, the budget scales with the
   declared size as data, and Result says why that number is right. Do not just raise 90 s.
   Then 2,000 and 20,000 points become ready and deliver.
What breaks (each needs a test or a stress case):
- load: 20,000 points: ready within the stated budget; memory stays within the budget file.
- far side: a server that answers slowly for some points: the rest become ready; the slow
  ones are reported by name, not a whole-source failure.
- kill: a kill during readiness: the next start is ready, nothing sealed twice.
- the tool itself: a lost reading outside any gap fails; inside a gap passes as declared.
- a month of running: nothing per point grows without a limit.
Settings, not code: budgets, sizes, what counts as ready.
Don't: raise a limit without a cause; touch the log format; add per-vendor code in shared parts.
Check: fmt; clippy -D warnings; `cargo test --workspace` (RUST_TEST_THREADS=2 on this laptop);
no-Docker smoke; the stress cases re-run with their new results in Result; tutorial
docs/tutorials/026-stress.md updated where the result changes.

## Owner decision (supersedes the timed-gap and 20,000-point requirements above)
A gap means possible loss between the last sealed reading and the next sealed
reading of each channel it names, by order, not time. Count sent values of that
channel strictly after its last sealed value and before its first value after
restart as declared. No clock widening or log-format change. Update the gap
documentation, rerun 2,000 points, commit, fill Result and set BUILT. The
20,000-point load and recovery of in-flight values after restart belong to a new
task and must be listed in Result. CPU-on-restart (39) and log size (40) stay outside scope.

## Result
Commit: this commit, follow-up to f4bcbe6; BUILT against the owner decision above, awaiting review.
Changed: gap coverage uses each channel's neighbouring sealed values and their independent send ordinals; timestamps and numeric value comparisons do not decide membership. Prior readiness, per-exchange budgets and size-profile fixes are retained.
Implementation: indexed per-channel reading order and bounded derived gap rows; overlapping gaps count missing values once. Open edges stop at captured sends; unwitnessed/ambiguous anchors cannot excuse loss. Destination loss, changed repeats, foreign receipts and reordering still fail.
Documentation: core gap/record comments, ADR 0007, ADR 0015's unchanged history-query hints, and docs/tutorials/026-stress.md now distinguish possible ordered loss from clock metadata. No log encoding, clock widening or recovery code changed.
Focused gates: 38 stress-tool tests PASS (clock independence, arbitrary values, overlaps, interleaving, open edges, hostile names, outside-gap and destination losses); cargo fmt --check PASS; core Clippy --all-targets -D warnings PASS; fixed gap-code tests 3 PASS, pinned Windows toolchain, two jobs/threads, no ignored tests.
Archived evidence recheck: original witness opened read-only; same 61,500 sent and 40,343 sealed/delivered now classify all 21,157 missing as declared, zero silent loss; shared comparator PASS. Original evidence unchanged.
Fresh 2,000-point rerun: readiness 6.204 s and 5.081 s (90 s unchanged); all 15 seeded kills, three outages/reconnects, and complete catch-up/counting ran against the existing source simulator and loopback destination.
Counts: sent 191,500; sealed/unique-delivered 150,845; declared lost 40,655; silently lost 0. Claimed sends match; unexpected/unknown receipts/ambiguous sends/source repeats/changed repeats/order errors all 0; 576 identical destination retransmissions permitted by the existing case policy.
Integrity/position PASS: independently received final prefix and acknowledged head both cover record 176,870; verify checks all 176,870 records, Hash chain OK; no post-seal loss or catch-up timeout.
Timing data: observed 11–13 s debug starts cannot fit the former 9 s load slots. Only this local profile now declares 500 s and a 15 s restart reserve; five kills per main phase remain. The initial shorter attempt was unqualified, preserved; readiness deadlines, other profiles and long-run duration are unchanged.
Resource caveat: full stress command exits FAIL solely for the existing collector CPU cap (340.52% > 200%); no budget was raised. Collector/runtime peaks 66,191,360/155,680,768 bytes satisfy memory caps. CPU-on-restart (39) and log size (40) remain outside scope.
Deferred to a new task: 20,000-point load and its unresolved handover timeout; recovering in-flight values after restart. This task accounts for declared loss, it does not recover those values. No 20,000-point end-to-end or long/other-OS qualification is claimed.
Evidence/tutorial: ../kyubi-evidence/027/order-decision (result, verification, readiness, effective policy, commands, per-missing-value gaps and focused logs); docs/tutorials/026-stress.md contains exact rerun commands and the CPU caveat. Prior whole-workspace/ordinary smoke evidence remains in ../kyubi-evidence/027.

## Review
Verdict: DONE (2026-11-16). Checked on the laptop at 2a5355a: fmt; workspace clippy
-D warnings; `cargo test --workspace` 1,916 pass, 0 fail, 35 ignored; no-Docker smoke, which
now includes the short stress forms. My own 2,000-point run: sent 195,500, sealed 156,654,
delivered 156,654, declared lost 38,846, silently lost 0, out of order 0, 512 identical
permitted repeats. Silent loss is gone; every missing reading lies between two sealed
readings of its channel with a gap between them.
Done means: 1 yes; 2 yes (load, kills, the tool's own negatives); 3 yes (tutorial updated);
4 yes; 5 yes; 6 below; 7 yes.
Still red, known, not caused by this task: every stress case fails the collector CPU budget
(hole 39), so the smoke set is red until 39 is fixed; read its counts, not its verdict.
Does not cover, now known holes: 20,000-point load (42), recovering in-flight readings after
a restart (41), the stress tool reading Kyubi's status file while Kyubi writes it on Windows
("Permission denied", 43). The 18 losses of task 026 cannot be classified after the fact.
