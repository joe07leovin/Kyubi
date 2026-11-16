# 027 — Two findings of the stress tool: declared loss, and 2,000 points
Status: STUCK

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
Commit: this commit; partial implementation, not BUILT.
Changed: timestamped bounded sent witnesses, indexed gap correlation, per-missing-value evidence, fixed-prefix readback, separate counting drain, honest partial/failure output; late queued sends remain witnessed after generation stops.
Changed: shared reviewed All/Any readiness (All preserves old serialized revisions), named quiet points, timed CLI stages; native subscription budgets per exchange, indexed selection/history membership, stop intake before draining.
Diagnosis: 4 x 500 monitored items completed in <1 s; later 3,500–4,000-item Publish arrays exceeded the default 1,000-entry decoder cap. Explicit size profiles restore 2,000-point readiness (4.496 s); 20,000-point readiness measured 30.430–37.740 s, without raising 90 s.
Frame check: 20,000 neutral mappings encode to 10,640,379 bytes; real package decoder now accepts them under its declared 16 MiB cap (existing host ceiling), with delivery batch limits unchanged.
Checks: fmt PASS; six affected crates Clippy -D warnings PASS; workspace 1,915 PASS, 35 ignored; final data-only destination-cap change scoped suite 7 PASS; Python stress 31 PASS, smoke 33 PASS/1 platform skip, passive witness 2 PASS; normal CLI partial-readiness regression PASS.
Smoke: 74 ordinary PASS/24 Docker skips initially; two stale business contract failures resolved by rebuilding declared artifacts and both paths PASS (76 ordinary paths total). Stress batch FAIL; nothing ignored or unqualified is claimed as a pass.
Complete isolated 2,000-point run: sent 61,500; sealed/unique-delivered 40,343; declared lost 10,551; unexplained 10,606; unexpected 0; source repeats 0; identical permitted destination retransmissions 576; order errors 0; WAL verifies 52,361 records.
Independent complete prior run also failed the same gap-coverage check (10,988 unexplained), confirmed again read-only. Example: last sealed value 72 received at 16:20:17.030 UTC; missing 73 sent at 16:20:13.829; the sealed gap starts at that later receive time. No timestamp widening or source-clock trust was added.
20,000 points: witnessed readiness kill sealed zero records; next start observes all points. Measured collector/runtime peaks 432,594,944/706,289,664 bytes satisfy memory caps; two full load attempts remain Prepared at shutdown and time out. Their counts are incomplete, not qualified loss totals.
Positive controls: real-broker one-point case PASS, 782/772/772 sent/sealed/delivered, 10 declared, zero unexplained; template case 1,338/1,338/1,338, zero unexplained, but fails the existing CPU cap. CPU-on-restart (39) and log size (40) remain outside scope.
STUCK: receive-time gaps cannot account for every earlier sent but still unsealed value at a kill; the strict check fails repeatedly. Deciding auditable in-flight uncertainty evidence must preserve existing gap meaning and the Brief's no-WAL-format-change constraint; the large handover failure also remains unresolved. Do not mark this task BUILT.
Tutorial: docs/tutorials/026-stress.md updated; durable review evidence in ../kyubi-evidence/027 (including failed attempts). Historical 18 losses lack send timestamps and cannot be retroactively classified; long-form and other-OS qualification not run.

## Review
