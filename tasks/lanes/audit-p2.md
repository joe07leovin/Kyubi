# Lane: audit-p2 — the remaining P2/P3 items of the system audit (edit on the laptop, build on the Mac mini)

Source: docs/reviews/system-audit-2026-11-23.md (read each item's full text there first).
Not yours: N01–N06, N08, N09 (done or with the core lane). N11 is open (the restart work was not N11).

## Items, in this order, one branch each: main-work/audit-n<NN>
| Item | What |
|---|---|
| N07 | Helm health probes test inspectability instead of runtime health |
| N13 | Update health probe can time out because its output pipe is full |
| N14 | Update fetch has byte caps but no end-to-end time budget |
| N15 | The affected gate misses changes to inputs outside crate directories |
| N10 | Prepared views keyed by an incomplete identity; reread the whole file |
| N11 | Document scan budgets are per file, not per scan or persisted collection |
| N12 | A top-K document query copies and sorts the whole candidate set |
| N16 | The screen role owns continuous document and learning computation |
| N17 | Configurable policy and declared metadata are still bypassed in places |
| N19 | A branch classifies list settings by English help text |
| N18 | SQL capabilities compile even when required operations are unsupported |

## NEXT after N07: tasks/lanes/store-changes.md (this builder, in this folder)

## Rules (rules.md applies in full)
- Find the cause; fix it whole. No retry, no longer timeout, no "flaky". A test that fails once is a fault.
- No hardcoded lists or limits: settings or pack data. No new coupling: read the architecture test before adding a dependency.
- Every fix proves load, failure and hostile input with tests (rules 14). "Assumed" is not done.
- Windows, Linux and macOS: no platform-only code without the other two.
- Edit on the laptop in C:\Users\User\Documents\ChatGPT\kyubi-audit only. Builds and tests run on the Mac mini, never on the laptop (16 GB): `powershell -ExecutionPolicy Bypass -File mini-check.ps1` pushes the branch there and runs the check.
- No tool or vendor names in branches, commits or files.

## Proof per item (paste to the architect)
1. What it was, with the file and line.
2. The fix in plain words.
3. The tests added, and that each fails on the old code.
4. `powershell -ExecutionPolicy Bypass -File mini-check.ps1` passed on the mini (affected check, base origin/main), with the crate count.
Push: `git push origin main-work/audit-n<NN>` (GitHub). The architect reviews and merges.

## After the audit items: port wanted work from old branches (docs/reviews/stale-branches.md on main-work/stale-branches)
Port the idea and its tests onto today's main; never merge the old branch. One branch each: main-work/port-<name>.
| Old branch | What to bring |
|---|---|
| ask-local | Local Ask model benchmark (examples, held-out set, measured scores) and its Ask HTTP changes. It breaks today's main: a new process-wide static (`STARTED` in kyubi-ask) the architecture test forbids, plus a build error. Pass the state in from the composition root instead |
| iec104-audit-fix | An unknown ASDU carries its CASDU and IOAs; loss is reported when an unknown type hits a selected point (main drops it silently, kyubi-iec104/src/package.rs) |
| finding-devices | Finding devices on the plant network, behind the Sources "Scan" button: generic over adapters, bounded, read-only, refusing public ranges unless allowed |
| finding-files | Finding named files and missing-information proposals (policy and word lists as pack data) |
| schema-formula-link | Formula groups (members_where), refusing a ratio averaged over members, record inputs filtered by field (OTIF per customer), schema computed fields, explain and replay (known-holes 15b) |
| rule-history-ui | Rules › History: why a version is as it is, compare any two, go back with approval; screenshots in the v27 style |

## (Parquet output moved to its own lane: tasks/lanes/parquet-output.md, another builder)

## Result — N07 (BUILT)
Commit: code verified at `53ba1de2`; the final branch commit adds this Result only.
Cause: `packaging/helm/templates/statefulset.yaml:68–82` used retained status/TCP reachability as runtime health.
Fix: opt-in bounded loopback probes observe the current role owner, progress and evidence storage; startup, liveness and readiness have separate meanings. Full/corrupt storage stays visibly blocked, not a restart loop.
Tests: current CLI, readable stopped snapshot, stale/killed owner, recovery, healthy idle, unavailable copy store, volume/cancellation/admission and malformed/oversized frames; normal callers and WAL format retained.
Old-code red: the original chart fails the new status-probe assertion; the old lease implementation fails the deterministic copied-descriptor regression. New typed probe tests include positive controls; not every new test was separately executed on an old binary.
Check output: `== fmt: ok`; `== clippy: ok`; `== architecture: ok`; `== tests: ok`.
`AFFECTED RUN PASSED: base origin/main, 119 crates, head 53ba1de2` — `powershell -ExecutionPolicy Bypass -File mini-check.ps1`, on the Mac mini.
Chart: installed pinned Helm lints/renders both roles and refuses 12 invalid configurations; `CHART CHECK PASSED`.
Gate prerequisites: explicitly release a lease despite copied descriptors; replace GNU-only fixture time with the declared Python clock; provision the existing pinned DuckDB fixture on the mini. Focused base 124, filesystem 10, updater 6 and Parquet 1 passed; no expectation or timeout relaxed.
Load/security: excess connections/frames refuse under configured budgets; cancellation keeps the storage permit until actual completion; stopped/malformed listeners never fall back to cached status. Regression coverage is in `kyubi-process` health, runtime CLI, WAL writer and Nexo tests.
Tutorial: `docs/tutorials/048-runtime-probes.md`.
Limits: native checks ran on macOS; Windows/Linux execution and a real Kubernetes deployment were not run here. No live plant or evidence data changed.

## Result — N13 (BUILT)
Commit: code verified at `95c31057`; the final branch commit adds this Result only. Stacked on gated N07 (`1b81e55e`).
Cause: `crates/kyubi-host/src/update/health.rs:27–59` waited for exit before draining stdout, so a healthy large answer filled the pipe and triggered rollback.
Fix: reuse the shared child owner, read a bounded whole JSON document concurrently with exit, under one captured deadline; stop/reap before returning errors and retain cancellation cleanup.
Settings: `probe_output_bytes` comes from update.toml; older settings inherit only this new shipped policy, while explicit zero/overflow refuses. No new engine dependency or hardcoded operating limit.
Old-code red: the unchanged wait-before-drain algorithm times out on the valid large-answer regression in an isolated mini worktree (`/tmp/n13-pipe-red.log`). Other cases are explicit negative/cleanup controls, not all individually run on an old binary.
Focused: 33 host tests and 6 normal updater CLI tests passed (`/tmp/n13-focused.log`).
Load: several pipe capacities of valid JSON finish; oversize stdout refuses its captured cap and the child is absent afterward.
Failure/security: silent child expires and is reaped; bad JSON and failed exit refuse without echoing fixture secrets; cancellation uses the existing owner to kill/reap; malformed explicit settings refuse.
Check output: `== fmt: ok`; `== clippy: ok`; `== architecture: ok`; `== tests: ok`.
`AFFECTED RUN PASSED: base origin/main, 119 crates, head 95c31057` — `powershell -ExecutionPolicy Bypass -File mini-check.ps1`, on the Mac mini.
Tutorial: `docs/tutorials/self-update.md`; actual signed-update CLI accepts the padded answer, rolls back a failed exit and refuses an oversized answer while keeping 9.0.0 active. `TUTORIAL CHECK PASSED`.
Limits: native execution verified on macOS; Windows/Linux execution and real service-manager upgrades were not run. No live service or plant evidence changed.
