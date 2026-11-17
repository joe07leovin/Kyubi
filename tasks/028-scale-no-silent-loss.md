# 028 — 20,000 points with nothing lost silently
Status: BUILT

Builder: the laptop (Windows, real disk). Branch: main-work/scale-no-silent-loss, from
origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/028-scale-no-silent-loss.md, then do it.`

Owner scope update (2026-11-17): stop repeated capacity qualification. Commit the current work, run plant-scale-20000 short once, record actual silent/declared/CPU figures and limits, and mark BUILT. Keeping up at 20,000 within budget moves to a new task; the original repeated-run Check below is superseded.

## Brief
Goal: WANT "Never break" (no silent data loss) and the targets (50,000 values/s; 2,000 channels
per source). Known holes 42, 39 and 43 (tasks/known-holes.md). Milestone M0 in tasks/ROADMAP.md.
Evidence (2026-11-17, laptop, main at 6f7c8bb):
`python tools/build_setup.py -- python tools/stress/run.py --case plant-scale-20000`
gave sent 595,000, sealed 274,601, delivered 102,910, declared lost 320,399, **silently lost
171,691**, and the collector over its CPU budget. Earlier runs: 0 silent once (2026-11-16
20:56), 56,000 to 356,000 silent in five others: the result depends on timing, so a race is
likely. Evidence folders: C:\Users\User\Documents\ChatGPT\kyubi-evidence\runs (the newest
`plant-scale-20000` runs; result.json, missing.jsonl, counts.sqlite, collector logs).
Do:
1. Find the cause of every silently lost reading at 20,000 points: where it is read, where it
   should be sealed or declared in a gap, and why neither happens. Write the cause in Result
   with the evidence that proves it. A reading Kyubi cannot keep up with must be sealed or
   declared lost in a gap, never dropped quietly; fix that first, before any speed work.
2. Then make 20,000 points keep up on the laptop within the declared CPU and memory budget, or
   show with numbers what limits it and what the honest sustained rate is on this hardware.
3. Hole 39: CPU over budget around each restart (about 250 % vs 200 %): find and fix the cause
   (suspect: the start-up check of the whole log, hole 23).
4. Hole 43: the stress tool fails reading Kyubi's status file while Kyubi writes it
   (`Permission denied ... state/operations.json`, Windows). Make the writer publish so that a
   reader can always read a whole file (or the reader retry only on that sharing error, with
   the reason in code); add a test that reads while writing.
Build on: tasks/026-stress-tool.md and 027 (the tool and its findings), tools/stress, the
collector's ingest path and its gap records (kyubi-core gap.rs), the source packages' sealed-
through acknowledgement.
Don't: change the stress tool's counting to make numbers pass; hide loss as "declared" without
a real sealed gap that covers it; raise the CPU budget.
What breaks (each needs a test or a stress case):
- load: plant-scale-20000 short, three runs in a row: 0 silently lost each time.
- crash: the same with kills (the case already kills): 0 silent; every loss inside a sealed gap.
- restart: CPU within budget at each restart; time to ready reported.
- a race: the cause found in step 1 gets a test that fails before the fix, every time.
- regression: plant-store-forward and template-store-forward still pass their counts.
Check: fmt; clippy -D warnings; `cargo test --workspace`; the three stress cases above, three
runs each, numbers in Result; docs/tutorials/scale-no-silent-loss.md (how the owner reruns it).

## Result
Commit: ea84df1 (live reader), a9f311c (measurement), 6533edf (active catalogue); this commit records the final single run. Branch main-work/scale-no-silent-loss, private origin/main base bcc1161.
Scope: BUILT under the owner's narrowed single-run instruction; the run FAILED. No zero-silent-loss or within-budget capacity pass is claimed; remaining delivery lag and restart CPU belong to the next task.
Cause confirmed in archived failures: a detached initial delivery reader reverified the WAL and lacked a growing sparse index; 171,691 / 190,086 sealed readings lacked destination receipts when drain expired. The remaining bottleneck is not fully diagnosed.
Built: delivery shares the writer's verified live reader; naming polling borrows the active snapshot; Windows atomic-cache reads share delete access and retry only native 5/32 with bounded settings. No WAL encoding, gap membership, comparator or CPU cap change.
Regression: installed real-disk delivery receives synced batches without ACKED while the old detached view does not; active naming survives an unreadable desired bundle; malformed/oversized/permanent cache failures remain failures and concurrent publication is checked.
Scoped checks PASS: fmt; affected-bin all-targets Clippy -D warnings; delivery regression; 14 reload tests; naming regression; 42 stress-tool tests; 23 smoke-tool tests. Optimized rebuild PASS; no ignored tests enabled.
Workspace: earlier full PASS 1,925/0 failed/35 ignored before naming follow-up, Docker disabled. Final rerun cancelled for the narrowed scope at 1,865 reported passed/0 failed; it was not a completed final gate.
One measured run: python tools/build_setup.py -- python tools/stress/run.py --case plant-scale-20000 --length short --binary target/release/kyubi.exe --no-build; release collector/source, debug destination, ordinary runtime; 3 kills. Earlier stopped wrapper had only preflight, no measurement.
Complete counts: sent 1,223,500; sealed 603,309; unique delivered 339,660; declared lost 620,191; SILENTLY LOST 263,649, all after sealing (missing independent destination receipts). All pre-seal absences are covered by real gaps.
Integrity: WAL hash chain OK, 709,857 verified records; out-of-order 0; 192 identical destination replays, no changed repeats. Evidence is retained; missing receipts are not excused or reclassified as gaps.
Peak sampled CPU: collector 303.83% versus 200% cap; owned runtime 335.94% versus 400%. Peak memory: collector 388.94/512 MiB, runtime 518.80/1,024 MiB.
Readiness after four starts: Running at 3.32/3.51/4.37/7.19 s; all fresh channels at 44.23/55.45/46.74/66.43 s from start. Startup CPU is included in sampling.
Limit found: over the 812.05 s whole exercise (including outages/restarts/drain), sealing averaged 742.95 readings/s and unique delivery 418.27/s, below the 4,000/s nominal fixture offer. Final ACK 466,162 versus head 709,855; the 90.27 s drain timed out. Sustained 20,000-point capacity and repeated regressions are deferred, not passed.
Evidence: ../kyubi-evidence/runs/kyubi-smoke-8fvi_cd6 (result.json, missing.jsonl, counts.sqlite, measurements, verify.log); .build-tools/028/owner-once.log. Tutorial docs/tutorials/scale-no-silent-loss.md. Real PLCs/broker restart, physical power loss and long retention remain unqualified.
