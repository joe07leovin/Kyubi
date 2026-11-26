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

## Result — N17 (candidate; depends on seed-owned N13)
Cause: global dispatch 10, document seal queue 16, updater sleep 50 ms and SQL field-name purpose inference bypassed declared owner policy/metadata.
Changed here: typed gateway.dispatch_per_s in host policy, default 10, admission ceiling retained; typed document seal_queue in document settings, default 16, checked against captured host admission capacity before allocation. Both activate on owner restart.
Metadata: seven native SQL-family packages supply credentials.toml; manifest/reference coverage validation extracted once and reused. SQL and profile capture refuse invalid declarations; profiles inherit or explicitly override. No names choose purpose; existing package credential meanings/bounds preserved in data.
Tests: non-default global/per-point dispatch behavior and serde/admission refusal; non-default document queue, exact FIFO/backpressure/disconnection and zero/missing refusal; renamed fields with equivalent purpose/limits plus missing/duplicate/unknown/non-reference/zero/hostile declaration refusal.
Updater: seed's N13 (7943fd9e, inherited 7c164734 fix) removes the polling loop completely. This branch does not duplicate that change; updater closure requires N13 merged and the combined revision gated.
Gate: queued on the mini; only editor rustfmt, TOML/reference inspection and git diff --check locally. No builds/tests on this laptop; old-code/current regression execution and affected gate remain pending, not BUILT.
Tutorial: docs/tutorials/declared-operating-policy.md; disposable budget/credential checks, no target writes or real credential resolution.
Safety: point rate ceilings, separate approval, immutable evidence and uncertain-write behavior preserved. No engine dependency edge/new external dependency. Shared contract consumers must be checked by the affected gate; no full-workspace command requested.
Limits: not a complete literal audit or platform/load certification. Default budgets preserved; development configs missing new required fields refuse explicitly. Profile/packaged data rollout still uses existing reviewed installation.


## N17 mini repair — local preflight passed; mini pending

- Merged `origin/main` at `23f2d429`. SQL conflict resolution retains credential declaration
  validation plus main's rule-evidence/context record declarations; neither behavior was dropped.
- Constructed the dispatch-budget fixture with its non-default field in the initializer.
  The same global/per-target assertions and rejection cases remain; no production policy change.
- Local PASS: pinned fmt plus Clippy `--locked --all-targets -- -D warnings` for all twelve
  changed crates (contract, documents, gateway, SQL sink, screen composition and seven native
  consumers), existing target reused, two jobs, incremental off. Clippy finished in 4m 00s.
- No Rust runtime tests ran locally. Fresh affected/runtime proof remains queued on the mini.
