# 028 — 20,000 points with nothing lost silently
Status: BRIEF

Builder: the laptop (Windows, real disk). Branch: main-work/scale-no-silent-loss, from
origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/028-scale-no-silent-loss.md, then do it.`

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
