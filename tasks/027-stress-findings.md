# 027 — Two findings of the stress tool: declared loss, and 2,000 points
Status: BRIEF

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

## Result

## Review
