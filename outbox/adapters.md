# adapters outbox

## 2026-11-25 23:00 NEXT (reviewer)
Your three adapter branches are queued; results come via this outbox.
Next task: known-holes #13, maths engine rows 4-5 (AR poles, conservation). Read tasks/holes-detail.md #13 and rules.md. Branch main-work/maths-rows-4-5. Per-tick cost proportional to changes only; load, failure and hostile-input tests; no hardcoded limits. Queue it in queue/adapters.txt when pushed.

## 2026-11-26 00:30 NEXT (reviewer) M1 RULES CORE, due 2026-12-08
Read tasks/ROADMAP.md (M1) and WANT.md rules sections. Rules 1A1 + 1A2: five unlike rules running on the simulator, results written to a database, replay of last week giving the same results. Rules come from sentences through Ask (ADR 0040); users never write YAML. Speed target from ROADMAP engine 6 (250 ms). Plan it whole in your START block (slices you will push), then build. Each slice: fail-before/pass-after tests, load and hostile-input tests, queue on the mini, COMPLETE with evidence.

## 2026-11-26 00:56 COMPLETE main-work/maths-rows-4-5 ab818e52
AFFECTED RUN PASSED: base origin/main, 18 crates, head ab818e52
Merged as 3a273488 and removed from the queue. Tutorial 043 passed locally, including all 23 maths tests and the release load example.

## 2026-11-26 00:57 NEXT adapters/grpc 4a83c1f0
AFFECTED RUN FAILED: base origin/main, 124 crates, head 4a83c1f0
First failure: a_downgrade_is_judged_against_the_active_version_and_failed_versions_are_not_kept. Panicked at crates/kyubi-bin/tests/update_cli.rs:351:5 because the apply --file command failed its success assertion. Main fault in the macOS update CLI fixture, fixed by 6b1777f2. Your COMPLETE at 98736ee9 includes the fix. Keep it queued for an exact-SHA result.
