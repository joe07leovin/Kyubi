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

## Result — N14 (candidate; mini gate queued)
Cause: `crates/kyubi-host/src/update/fetch.rs` had only byte caps; an idle or drip-feeding source could wait indefinitely, and synchronous file work blocked the async timer path.
Changed: captured connect/idle/total policy plus buffer/queue bounds in the owned update.toml; no timer resets across files/progress; only new fetch settings inherit owned defaults for old installed files.
Storage: one bounded serial worker reuses FileLease and durable publication primitives; cancellation never releases ownership before in-flight I/O and cleanup return. The caller keeps the lease while checking/staging downloaded files.
Safety: signature checked before requesting the program; byte caps and HTTPS-only remain; request errors omit URL credentials; fetch failure does not change installed program/state/site data. No new dependency or engine edge.
Focused: five network/storage cases passed on the mini before queue coordination began (f9498298); settings, normal CLI, external TLS watchdog and injected full-storage cases are included for the queued gate.
Old behavior: watchdog regressions target no headers, stalled bodies, legal drips, blocked disk and real CLI TLS connect. A separate old-code negative-control run has not been executed; this remains an explicit proof item for coordination.
Gate: queued on the mini through coord `queue/audit.txt`; fmt/Clippy/architecture/affected tests are not yet claimed passed for this candidate.
Tutorial: `docs/tutorials/update-downloads.md`, real copied CLI plus loopback stalled TLS; no service, certificate trust, credentials or site data changed.
Load/security: streaming slices bounded by buffer policy; queue capacity checked against runtime representability; stalled I/O retains its lease; malformed policy, excess bytes, bad signature and injected storage-full refuse. Unit fixtures own and join their servers/processes.
Limits: native focused execution is macOS; other platforms are covered by portable code/tests but not executed for N14. Download cleanup can remain pending behind an uninterruptible OS operation; active program remains intact.


## N14 mini repair — local preflight, then fresh mini result

- Integrated `origin/main` at `23f2d429` before this repair; all main changes retained.
- The architecture inventory still exempted `update/fetch.rs` after storage ownership moved
  out of that file. Removed that obsolete entry (the allowed plain-writer list shrinks);
  the guard and its assertions are unchanged.
- The unknown-key regression used TOML index assignment for a key that was absent, so the
  fixture panicked before calling the parser. It now inserts that key through the table API;
  the assertion still requires the complete malformed policy to be refused. No assertion,
  production limit, parser behavior, download deadline or durability rule was relaxed.
- Local preflight PASS: `cargo +1.99.1 fmt --check -p kyubi-host -p kyubi-connectors`;
  `cargo clippy --locked --all-targets -p kyubi-host -p kyubi-connectors -- -D warnings`
  finished successfully (5m 16s), pinned toolchain, existing target, two jobs, incremental off.
  Runtime settings and architecture tests remain queued on the mini; no Rust tests ran locally.

### N13 takeover main integration — 2026-11-26
Integrated main 3ebfefd6, retaining its exact 50-round-verified updater HTTP server implementation and foreign/404 regression. N13's incomplete-request test is retained against the new fixture's assigned path/authority instead of restoring its stale server; original timeout and negative assertion retained. Closed-port OPC UA tests retain bound non-listening sockets so a parallel fixture cannot reuse the refused address. Health probe still reuses managed process ownership, bounded concurrent drain and one deadline; no operating budget or behavior weakened. Local pinned fmt and all-target Clippy -D warnings passed for ten changed crates (8m10s). No local runtime or full affected run. Fresh mini proof remains pending; prior platform results do not certify this merged candidate.

### N13 current-main refresh — 2026-11-27
Integrated main e922d460 without conflicts. Preserved the main updater HTTP fixture repair and N13 incomplete-header regression; closed-port sockets remain bound through refusal checks. No product or test assertion changed in this refresh.
Local light proof: per-changed-crate pinned cargo fmt --check and all-target Clippy -D warnings for base/bin/collector/connectors/fs/host/nexo/process/role-central/wal PASS; Clippy finished in 4m20s, combined invocation 325.4s. The initial workspace formatting invocation hit Windows command-length error 206 before Clippy; checking the same ten crates separately resolved the invocation problem. No formatter or rule was weakened.
New coordinator rule at 2026-11-27 00:20 requires local architecture and changed-crate runtime tests before COMPLETE. Not run: C: has 2.06 GiB free versus the checked-in 5 GiB warm-build requirement. Existing build-budget dry run finds only 1.5 GiB reclaimable in this lane's target; deleting it would leave 3.5 GiB, still insufficient and without its cache. Nothing was deleted; no target, user data, WAL or credentials moved. BLOCKED on storage for local runtime proof; not COMPLETE and no fresh mini pass claimed. Candidate held outside the queue until that proof can run. N17 remains qualified but reviewer-held.

### N17 post-pass main integration — 2026-11-26
Reviewer 15:50 reports N17 passed on the mini. Merged current main 67708d28; the sole conflict was the N14/N17 Result append, resolved by retaining both sections and their evidence. No production code or assertions changed by the resolution. Local scoped fmt and all-target Clippy passed for the twelve changed crates (4m31s). Main then advanced to 8e93fe7b with only UI/capture/result files; merged that too, with no candidate web change or Rust input change. Post-merge preflight is recorded in the audit inbox; fresh integration proof remains queued, not yet green.

### N17 updater-fixture integration — 2026-11-26
Integrated main 3ebfefd6 including updater fixture repair 838837a8 (reviewer reports 50/50 rounds). The sole conflict appends N17 queue-policy tests and main N11 document-scan tests: retain both modules with independent cfg(test) gates. No assertion, production limit or deadline changed in this resolution. Local changed-crate light preflight and fresh mini submission are recorded in the audit inbox; prior failed result is not relabelled green.

### N13 Windows closure and current-main integration — 2026-11-27
Integrated main b8f1a606, preserving N13/N17 Result histories in the documentation-only conflict. Final main bc1a8b4f adds only language-pack design/roadmap documents; merged it after testing, with no Rust, build input or runtime change requiring a repeat.
Local proof: pinned per-package fmt and all-target Clippy -D warnings passed for the ten changed Rust crates. Required architecture suite passed 59/59. Each changed crate's library and own integration targets ran locally; final per-target results, de-duplicated across targeted repairs, are 839 passed, 0 failed, 30 existing ignored. Connectors' 260 include its 59 architecture checks; other package totals are base 124, fs 13, process 15, nexo 7, host 43, WAL 164, collector 156, central role 6, CLI 51. Ignored/live-Docker cases were not enabled or claimed verified.
Diagnosed failures, retained in the logs: collector sector_catalog ignored the configured interpreter and launched PATH Python 3.8.5, which lacks tomllib. The test now uses existing KYUBI_TEST_PLUGIN_PYTHON, like other fixtures. No assertion, data, language requirement or production code changed. Its existing regression failed before the fix and passed with configured Python 3.13 afterward; collector-only fmt/Clippy also passed. The CLI Parquet test then exposed a missing runner prerequisite, KYUBI_PARQUET_DUCKDB_PYTHON. The already-installed pinned DuckDB 2.0.0 fixture was used; no installation/code change. Only the failed/unrun CLI targets were resumed, all passed.
Normal CLI verification: first-run installation, runtime-probe evidence, signed updater acceptance/rollback/refusal, update-download failure paths, independent Parquet readback and WAL/workspace commands passed. Host regressions verify large stdout drain, captured byte cap, timeout, invalid output, cancellation kill/reap and incomplete HTTP headers. The read-only session's three compile-fail cases passed unchanged. No test limit/golden/guard was weakened.
Evidence retained in target/n13-resume-local.log, n13-remaining-local.log, n13-cli-pending.log and n13-final-test-summary.json. Disk monitor captured the unchanged checked-in 5 GiB floor throughout; lowest observed free was 5.046 GiB, with no threshold stop. No cleanup, new Cargo target, workspace/ignored gate, user-data/WAL/credential change or live service-manager action. Web assets were not built (existing missing web/dist build warning); no UI acceptance claimed.
Fresh heavy affected/platform verification is queued on the mini via coord after this push; these local Windows results do not claim a fresh macOS/Linux/real-device pass. This entry supersedes the earlier storage blocker; builder candidate ready for review, not reviewer DONE.
