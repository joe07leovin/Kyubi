# Lane: audit-p2 — the remaining P2/P3 items of the system audit (edit on the laptop, build on the Mac mini)

Source: docs/reviews/system-audit-2026-11-23.md (read each item's full text there first).
Not yours: N01–N05, N08, N09 (done or with the core lane). The coord audit NEXT assigns the N06 pending-seal cancellation follow-up to this lane; its original admission work is retained. N11 is open (the restart work was not N11).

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

## Repair — identity verifier preflight (2026-11-26)
Cause: pinned Rust deprecates AtomicUsize::fetch_update; -D warnings correctly stops the verifier candidate.
Changed: the requested try_update rename also failed incompatible_msrv (stable since 1.95, repo minimum 1.89). Use a compare_exchange_weak admission loop with the same AcqRel/Acquire ordering, captured policy budget and RAII release; no lint suppression, MSRV increase or role/nonce/token/limit/acceptance change.
Tests retained: challenge_capacity_busy_admission_and_one_use_are_explicit and concurrent_replay_has_one_winner_and_signed_load_keeps_state_bounded cover refusal without consuming an attempt, one replay winner and released capacity. Added a synchronized 16-caller admission regression: exactly three held slots, no over-admission, all capacity released. Runtime remains mini-only.
Integration: current origin/main dd0b8be7 merged; scoped fmt/Clippy results filed in inbox/audit.md. Held outside the two-slot mini queue; no login integration or new M2 slice claimed.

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

## Result — N19 (candidate; mini gate queued)
Cause: web ConnectionStep inferred lists from English help plus default samples, and String-coerced arbitrary array entries; empty Modbus groups [] were misclassified despite its Vec<Group> parser.
Changed: SetupValueKind::List declares string/object element shape and uniqueness, host-validated inside existing byte budgets; 13 fields in 12 shipped packages explicitly migrated, including object Modbus groups and Telegraf points. No vendor/name/prose checks in shared runtime.
Form: existing line editor for declared string lists only, accessible inline errors, invalid text retained, Save/Test/Add gated from actual values. No object-to-string coercion, trim/drop or object JSON rewrite; localized help shown unchanged. Existing text fields remain text.
Tests: Rust empty string/object lists, localized declaration, CRLF, mixed shapes/controls/duplicates/oversize; Vitest all shipped declarations, locale/default independence, exact large-integer object transport, invalid value preservation and full normal-form refusal/correction/submission.
Gate: queued on mini; no builds/tests on laptop. Editor rustfmt, TOML/source inspection and git diff --check only; compilation, frontend checks/browser walk and separate old-code execution remain unverified, not BUILT.
Tutorial: docs/tutorials/typed-list-settings.md. Kyubi UI skill and supporting React/composition/UX skills consulted; no layout/theme/token changes or new dependencies.
Design: retained the existing form and parser per closure; object lists keep their prior object-value editor, not a new raw-data flow or a string editor. A new structured object editor is outside this scoped transport fix.
Safety: host repeats shape/byte/unique checks; declared values do not grant source/network/activation rights. Wire values remain JSON arrays and existing drafts/data are preserved.
Limits: no throughput/platform/browser acceptance claim before queued proof; no arbitrary JSON Schema editor. Protocol-specific point/group checks remain in their adapters.

## Repair — N19 integration preflight (2026-11-26)
Cause: main's SetupDraft settings match missed the declared List kind; the browser's strict choices decoder also omitted it, preventing the normal form from opening. New fixtures had widened element types and forbidden assertions.
Changed: lists use the shared contract validator in the draft, retaining existing scalar draft semantics and exact bytes; the browser explicitly decodes string/object plus boolean uniqueness and refuses malformed declarations. Fixture typing corrected without casts or suppressed checks.
Regression: normal draft edits cover CRLF, empty arrays, duplicate policy, controls, malformed/mixed/oversize values and exact u64 object bytes. Client decoding and the full form exercise refusal, correction and canonical submission; the old browser decoder failed the normal-form test before this repair.
Integration: origin/main dd0b8be7 merged. Local typecheck PASS; focused Vitest PASS, 3 files / 41 tests. Local fmt and all-target Clippy PASS for adapter-contract, engine-api and front-door; web lint PASS.
Proof boundary: Rust runtime/architecture and cross-platform tests remain mini-only; held outside the two-slot queue until N14 or N17 completes. No browser acceptance or mini green claimed; no UI layout/theme change, new setting or dependency.

## Result — N16 (candidate; mini gate queued)
Cause: `kyubi-role-screen/src/lib.rs:Prepared::start` created Ports/workers only when Door.prepare accepted enabled HTTP settings; dropping/restarting that owner recreated backend computation.
Changed: the role composition registers backend and HTTP as separate services; one bounded process-local ownership slot, no static. Backend starts independently of front-door.toml; HTTP attaches to the existing read/command capabilities and never starts workers.
Safety: duplicate backend/cross-site attach refuses; failure to bind HTTP leaves the backend owner intact. Existing engines, stores, settings, record/approval paths reused; no dependency changes or engine-to-engine edges.
Tests added: normal-role preparation with HTTP disabled (old path yields zero backend services); actual HTTP off/on/restart including a phase with no HTTP, identical independently read canonical document WAL records and learned ranges; occupied bind, duplicate ownership, hostile upload and exact writer-close event.
Local Windows proof (2026-11-27): pinned per-crate fmt and all-target Clippy -D warnings PASS. The initial library run was 120 passed / 4 failed; focused repairs passed those four without repeating the 120 successes (124 distinct cases now successful, zero ignored). No separate integration targets exist. Required architecture suite PASS, 59/59. Wider affected/platform gate is queued on the mini, not yet green; no full-workspace or ignored tests ran locally.
Tutorial: `docs/tutorials/headless-site-views.md`, one disposable walk against real HTTP binding and local sealed logs.
Load/security: three document phases and 24 sealed readings per mode, no browser requests driving progress; one owned backend; hostile input changes no document set. Existing broader role suites remain part of the affected gate.
Limits: service lifetime is independent; Cargo/install capability is still the existing screen role. This does not create a new headless feature/profile, split crate packaging, certify high throughput or prove other platforms before mini results.

## Repair — N16 native fixture closure (2026-11-27)
Cause: lifecycle fixture preparation called synchronous mapping admission inside an active Tokio runtime; three privacy scans read live Windows WAL lease files. Waiting only for access-log close was insufficient for the upload case with a separate document writer.
Changed: prepare the lifecycle site before entering the existing runtime; reuse access/document close receipts before unchanged whole-directory plaintext scans. No file exclusion, lock, assertion, deadline, limit or production path was relaxed.
Evidence: all three HTTP lifecycle cases PASS (33.44s); all three originally failing privacy cases PASS after their own fixes. The first upload-focused run retained one locked-document failure, then only that failed case was resumed after adding its document-close receipt (PASS, 7.68s). Initial failures remain in target/n16-current-local.log and target/n16-fixture-local.log; final scoped proof is target/n16-fixture-final.log. Final scoped run exited 0; minimum monitored free space 13.934 GiB against the configured 5 GiB floor. No cleanup or deletion.

## Repair — N16 main integration (2026-11-26)
Cause: both N16 and main appended tests at the same end of front_door_tests.rs; mini could not merge them.
Changed: retain both the backend_lifecycle module and main's ended helper plus program-file/cross-site tests. Main's independent changes to lib.rs are preserved. All-target Clippy then exposed the old occupied-port fixture lacking its backend owner: start it through Service, assert it survives HTTP bind failure, and shut it down explicitly; no test removed or weakened.
Integration: origin/main dd0b8be7 merged; scoped fmt/Clippy result filed in inbox/audit.md. Lifecycle runtime, byte-identical document WAL/learned ranges, refusal/cancellation and main's added tests remain mini-only. Held outside the two-slot queue, not mini green.


## Result — N15 (candidate; mini gate queued)
Cause: `tools/affected.py:touched_crates` ignored runtime config, tools, deployment and workflow inputs, selecting no behavior tests for the audit's four examples.
Changed: reviewed `.github/affected.toml` ownership/check data; transitive Cargo consumers preserved; literal external Rust includes select their readers; unknown inputs and invalid rules refuse before any build/cleanup.
Scoped: additive rules and de-duplicated external checks; documentation-only edits run selector tests, not all crate tests; previews cannot override the actual gate diff. Git paths now use NUL delimiters, preserving spaces/newlines.
Proof added: all four actual old-selector cases fail the same owner assertions; current selection, workflow/deploy consumers, dependency kinds, map extension, external-check failure, hostile paths, unknown rules, combined load and no-workspace documentation cases.
Packaging: one portable disposable chart-renderer fixture verifies shipped templates/schema/places and installer input refusal; no system installer or service is run.
Gate: queued on the mini via coord; AST parsing and git diff --check only on the laptop. No affected gate or regression execution is yet claimed green.
Tutorial: `docs/tutorials/selected-checks.md`; preview actual inputs, refusal, regression/negative-control and real gate commands.
Load/security: duplicate inputs do not repeat selection work or commands; no shell evaluation; escaping/symlink paths and unknown consumers refuse; frozen old code runs only inside a test namespace.
Limits: selection/renderer fixtures are portable but platform execution and mini result remain pending; dynamic Rust includes need a reviewed map entry. Actual cloud, Helm cluster and platform installation are not claimed.

## Repair — N15 main integration (2026-11-26)
Integration: merged origin/main dd0b8be7; main's seed gate was retained by Git but its new ontology inputs were unclassified. Normal --list --path tools/seed_ontology/import_seed.py reproduced refusal (exit 2) before any build or test.
Changed: declare that existing seed check in affected.toml, map seed/ontology/dictionary inputs to it, and remove the duplicate imperative path switch. Sector pack inputs also select their existing cross-platform tests and actual context/collector consumers. No ignored path, catch-all owner or reduced gate.
Regression: seed tool, generated dictionary, core ontology, nested pack and provisioner inputs retain exact check/owner sets; all original hostile/unknown-input and frozen pre-fix negative controls retained. No Python or Rust runtime tests on laptop; queued mini proof still required.
Local proof: Python syntax/TOML PASS; no-build selection previews PASS (original seed preview refused before repair). Pinned fmt and all-target Clippy -D warnings for kyubi-connectors PASS (1m23s); actual diff selects 0 Rust crates and affected/package external checks. Python/runtime proof remains mini-only. Held outside the two-slot queue, not COMPLETE or mini green.

### N15 queued submission — 2026-11-26
Merged current main 8e93fe7b; sole conflict was the N14/N15 Result append, resolved by keeping both histories. No gate selection, policy ownership or test assertion changed in this merge. Local PASS: changed Python syntax/TOML; normal no-build selection preview (0 Rust crates, affected/package checks, no web); pinned architecture-crate fmt/all-target Clippy -D warnings (59.80s). Fresh Python/runtime/architecture proof is queued on the mini; prior held status above is historical, not a green result.

## Result — N15 rename REDO and selection evidence (2026-11-26)
Cause/fix: Git collapsed a real config-to-docs rename to its destination in both committed and working diffs. Both diff calls now use --no-renames, preserving deleted-source and added-destination ownership. No config/data was moved in this checkout.
Regression: the new real-Git test failed before the fix (only docs/moved.md); it now passes for staged and committed renames with both document owners retained. Actual 8ed03607 remains a negative control for both states. Fixture Git uses explicit child environments, avoiding a diagnosed Windows empty Git-config value leak; existing assertions and four-input negative controls remain.
Light proof: Python 3.13 `-m unittest -v tools.tests.test_affected tools.tests.test_package_chart`: `Ran 20 tests in 29.290s` / `OK`; both old-code controls printed. No Rust or web source changed in this repair; no Cargo build/test, Cypress, screenshots or full affected run on laptop.
Prior mini evidence is for candidate 8ed03607, tested merge 918812b5, not this rename repair. Source: `~/checkq/results/main-work_audit-n15@8ed03607.log`, result exit=0. Architecture: 58 passed. Exact log excerpts:
```text
== affected: /Users/xiaojoe/.local/bin/python3 -m unittest tools.tests.test_affected
Ran 17 tests in 1.109s
OK
NEGATIVE CONTROL: four ownership assertions fail on actual pre-fix source
== affected: ok
== package: /Users/xiaojoe/.local/bin/python3 -m unittest tools.tests.test_package_chart tools.tests.test_package_card tools.tests.test_release_screens
Ran 9 tests in 0.015s
OK
== package: ok
AFFECTED RUN PASSED: base origin/main, 0 crates, head 918812b5
```
Five whole real commit diffs from this week, each SHA^ to SHA (no cherry-picked path subset). Old selector from main 3ebfefd6, new selector on this branch, both using the same 128-crate graph captured at 3ebfefd6. Both always select fmt and architecture; Rust below means Clippy plus tests of that affected set. Previews only; none of these five gates was executed.

| Real diff | Old selected checks | New selected checks |
|---|---|---|
| web-only `7608d1ef` (2 files) | common; web | common; web; affected |
| single-crate `bcbdfab5` (1 files) | common; Rust (2 crates) | common; Rust (2 crates); affected |
| core-crate `e7c837a8` (9 files) | common; Rust (128 crates) | common; Rust (128 crates); affected |
| docs-only `1007d0aa` (1 files) | common | common; affected |
| tools-only `f8078a8a` (5 files) | common | common; affected; build-tools |

The core diff e7c837a8 includes Cargo.lock, so both selectors intentionally pick the whole workspace. The single-crate diff bcbdfab5 changes only host's HTTP fixture; web 7608d1ef changes only web files; docs 1007d0aa only one Markdown document; tools f8078a8a only five tool/budget files. Full paths and UTC dates were checked against Git.
Submission: main 3ebfefd6 merged. Held outside the two-slot queue (N17/N13); no fresh mini pass or COMPLETE for the rename repair. This is a gate/tooling change, with no plant data, WAL, credentials, protocol behavior or operating limit changed.

### N15 current-main proof refresh — 2026-11-27
Integrated main e922d460 cleanly (merge 6c21b289). Tooling-only candidate; selector code, required regression assertions, actual mini excerpts and five whole-diff comparison above are preserved. Local Python 3.13 focused selector/package-chart suite: Ran 20 tests in 215.590s, OK, exit 0. Both negative controls printed: actual 8ed03607 loses the old owner for staged and committed Git renames; the earlier source fails the four ownership assertions. No Cargo build or full gate was invoked for this Python-only repair.
The recorded mini lines remain evidence for 8ed03607 tested at 918812b5, not a fresh mini pass for the rename fix. This refresh is held behind N13 qualification; not COMPLETE or queued. N13 light checks passed but the newly required local Rust runtime proof is blocked by laptop storage; no later Rust/advisory task started out of order.


### N15 proof closure — 2026-11-27
Integrated current main bc1a8b4f (merge b185624e), retaining N17's independent Result history. Grouped N15's existing proof with its own finding rather than adding another competing EOF append beside queued N13. No selector behavior, ownership policy, test assertion or Rust code changed in this refresh.
Local Python 3.13 focused selector/package-chart suite: Ran 20 tests in 34.285s, OK, exit 0. Both actual old-code negative controls passed: four ownership assertions fail before the selector fix; staged and committed real Git renames lose the old owner before --no-renames. Normal tools/affected.py --list: changed files 8, touched/affected Rust crates 0, external checks affected/package, no web. No Cargo build or full affected gate was run on the laptop for this tooling-only candidate.
Requested evidence is above: exact earlier mini log lines showing test_affected and test_package_chart executed and passed, plus old/new selections for five entire real diffs (web, single crate, core plus lockfile, docs, tools). The comparison explicitly names its captured graph revision and is a selection preview, not five executed gates. Earlier mini pass is 8ed03607 tested at 918812b5; fresh rename-candidate heavy proof is pending, not misrepresented by that old result.
Disk guard stayed above the unchanged 5 GiB floor (minimum 23.786 GiB), no cleanup. Source/data/WAL/credential semantics untouched. Queued second after N13 via coord, at most two branches. Builder ready for review, not reviewer DONE.

### N15 folder-ownership closure — 2026-11-27
Reviewer accepted d65dfcab's proof and mini pass but reproduced refusal when combined with ontology-driven-views. Current main 00154cc4 (including required 3245a5e6 and merged N13) is integrated. This repair changes ownership data/tests and the existing tutorial only; selector logic and Rust code/dependencies are unchanged.
Cause: folder homes were absent from the reviewed map, so dynamic generator/fixture readers and binary lane captures had no declared owners. Added recursive folder rules for generate/ (both generator components), fixtures/ (shared generator/ingestion/rule fixture consumers), and lane *-proof/ captures as documentation. The requested main-folder inventory also exposed rules-packs/, syntax/ and testdata/; these now declare their existing consumers, rather than a workspace-wide fallback. Literal include readers remain additive and unrelated unknown folders/behavior inputs still refuse.
Regression evidence: the four new tests failed before the data fix (unclassified nested templates, fixtures and captures; inventory listed five missing data homes). The inventory recognizes existing structural Cargo/connector/web ownership and compares the real NUL-delimited Git tree of origin/main with validated reviewed rules, without a frozen folder list. It checks home ownership, not blanket acceptance of every new file within a home. Nested future pack/fixture names, existing literal readers, proof-only selection, unknown lane scripts, unknown top-level folders and bounded explicit consumer sets are covered; all original hostile-path/failure/old-code controls remain.
Local Python 3.13 focused gate: Ran 24 tests in 81.553s, OK, exit 0; both previous negative controls printed. Normal --list previews: generator template has 2 direct/3 expanded consumers; perspective fixture has 5 direct/39 expanded consumers; nested lane proof has 0 Rust consumers, only affected external checks; unknown new folder refuses with exit 2. No selected Rust gate was executed by these previews.
Original-path replay: refreshed ontology-driven-views at 9275ed4b, compared against the reviewed d65dfcab common baseline, and combined its 70 actual changed paths with N15's 8. The old d65dfcab policy reproduces refusal across all three reported families. The repaired policy classifies all 78, including 13 pack files, one fixture and 26 lane paths. Its preserved Cargo.lock change selects all 128 crates in the preview; this is the existing lockfile rule, not a new fallback or an executed workspace gate. No peer code was merged or compiled for this replay.
Evidence: target/n15-folders-before.log, n15-inventory-before.log, n15-folders-final.log, n15-folder-*.log, n15-trial-replay.log and n15-trial-paths.txt. Tutorial extended with verified no-build pack/proof examples. Storage guard remained above 5 GiB (minimum 21.543 GiB); no cleanup, new target, user data/WAL/credential or test-limit change. No Cargo build/full-workspace/ignored/UI gate on laptop for this Python/TOML repair. Earlier accepted mini proof is not reused as a fresh pass for this changed ownership map; fresh mini verification queued via coord after push.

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

## N18 Result — BUILT; refreshed scoped proof below, mini gate pending

- Cause: `kyubi-sql-sink/src/lib.rs::Database` mixed raw SQL and transaction operations.
  Required transaction operations returned default `Protocol`, and rollback inherited a
  no-op; raw drivers therefore compiled as row transactions without implementing them.
  No broken transaction in the existing production profiles is claimed.
- Change: required prepare/begin/put/commit/rollback remain on the existing `Database`
  coordinator port. Raw SQL moves to `Driver`; optional binding is an explicit
  `Parameters` port with both operations required, replacing the `binds` boolean.
  `Planned` retains the one existing transaction coordinator; all four native driver
  consumers and catalog/site-mapping readers use the appropriate port. No dependency,
  SQL/layout format, timing/size setting, WAL, audit or approval change.
- Reviewed construction: both `new` and `with_layout` refuse a bound profile without a
  parameter port before SQL is sent. SQL setup requires a reviewed profile (every shipped
  SQL destination has one); unprofiled raw `Connect::connect` callers remain available,
  but a raw driver is no longer cast directly into a delivery transaction.
- New regression proof: two compile-fail documentation examples cover an empty transaction
  and missing rollback; both examples compiled on the old interface (execution comparison
  pending). `reviewed_composition_refuses_missing_parameters_before_any_statement` covers
  the old `with_layout` acceptance hole. Positive compile-time checks pin the real
  PostgreSQL/MySQL transports and their profile-backed transaction types; their existing
  installed-process conformance/replay/outage/hostile suites remain unchanged and queued.
- Load/security/failure: capability dispatch tests exercise a bounded 256-row fixture in
  order, exact types/hostile text, absent parameter support with zero raw SQL calls, and
  transport failures without false sent entries. Existing coordinator tests still cover
  put failure, permanent refusal and ambiguous commit with rollback and no acknowledgement.
  This is not a plant throughput qualification; no queues or retained state are added.
- Tutorial: `docs/tutorials/database-capabilities.md`. Developer contract change only;
  no new operator workflow. Windows/Linux/macOS source is common, with no platform branch.
- Verification here: pinned editor rustfmt and `git diff --check` only. Per the current
  coordination protocol, no laptop Cargo/test execution and no direct mini SSH run.
  Affected gate, two real-consumer simulator runs, doctests and executable fail-before/
  pass-after evidence are queued on the mini, not yet verified. Not marked BUILT.


## N18 mini repair — current-main integration and typed pairs

- Integrated `origin/main` at `23f2d429`; the PostgreSQL append conflict keeps both the
  parameter/transaction-port check and main's rules-evidence routing check.
- Replaced constant-sized `chunks_exact` iteration with typed array chunks and asserted that
  the remainder is empty. All original sequence, type, hostile-value and failure assertions
  remain; the pair completeness assertion is stronger, never widened to make a check pass.
- Local fmt passed for the exact ten-crate affected closure. Scoped all-target Clippy uses
  the same existing target and two jobs; runtime Rust tests remain on the mini only.
- N14 and N17 occupy the two allowed mini slots. This existing red repair is prepared locally;
  it must not be called mini-green or submitted as a third queued branch.

- The local consumer check exposed a newly merged rules milestone fixture inheriting the old
  failing prepare default. Its existing table creation now belongs to its explicit prepare
  implementation; the same test prepares again after reopening and retains exact row/count/
  replay assertions, proving idempotent preparation preserves evidence. No no-op stub added.

- Local preflight PASS after that concrete integration fix: pinned fmt plus all-target Clippy
  with `-D warnings` for the ten-crate affected closure; repaired run finished in 17.75s.
  The initial run correctly failed at the missing required prepare; nothing was skipped.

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

### N18 held candidate refresh — current main e922d460
Merged current main. The sole conflict appends lane Results, resolved by retaining both histories; all SQL capability, ordering/type/failure, transaction/rollback, direct-consumer and conformance assertions remain. Required operations still have no unsupported/no-op defaults; parameter transport remains an explicit optional port, and the existing shared coordinator is reused. Local pinned fmt and all-target Clippy -D warnings PASS for the ten-crate union of changed crates/direct consumers (1m44s), existing target, two jobs, incremental off. No local runtime/full affected gate. Fresh mini runtime/platform proof remains pending. Held outside the two-slot queue, not COMPLETE.

### N19 held candidate refresh — current main ee794ff5
Merged current main. Kept main's essential/advanced grouping, field-specific refused-connection notices and reconnect label together with declared-list Save/Test/Reconnect refusal. Both the localized-list operator test and main's essentials regression are retained independently. No new layout, CSS token, library, operating limit or protocol/name switch. Local PASS: pinned fmt and all-target Clippy -D warnings for adapter-contract, engine-api and front-door (1m36s), web typecheck, configured lint, focused Vitest (3 files, 45/45). Existing target and locked node_modules reused. Fresh mini runtime/platform/browser evidence remains pending. Held outside the two-slot queue, not COMPLETE.

### N16 held candidate refresh — current main ee794ff5
Merged current main, retaining the independent backend lifecycle module plus both N10 prepared-cache identity regressions and N14 Result history. Main's N11 scan limits and tests remain intact; no production policy, deadline or assertion was relaxed. Local PASS: pinned fmt and all-target Clippy -D warnings for kyubi-role-screen only (2m53s; native environment setup occurred before compilation), existing target, two jobs, incremental off. Runtime off/on/restart WAL/learned-range equivalence remains a fresh mini proof item. Held outside the two-slot queue, not COMPLETE or runtime green.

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

### N16 retained-owner review repair — 2026-11-27
The prior e0ba3455 mini run passed (2 crates, exit 0, 1.2m), but review found its stop path cleared the ownership slot while callers still held Ports. The new native regression fails on that implementation: replacement admission reaches Ports::start and returns "cannot open the access log: opening the WAL failed" instead of the ownership refusal (0 passed/1 failed, 3.34s; target/n16-retired-before.log). This was a reproduced ownership-path failure, not a flaky WAL test.
Stop now marks the existing bounded weak slot retired: new attachments refuse, and replacement admission still checks the same weak reference before starting workers. Two retained borrowers each prevent restart; after both release and actual document/access writer-close receipts arrive, restart and shutdown must succeed. No dependency, setting, format, data or timeout change. Fresh local Windows PASS: pinned crate fmt; all-target Clippy -D warnings (1m59s); complete changed-crate library suite 125/125 (436.38s, zero ignored), including the new failed-before/fixed-after regression and all previous HTTP/WAL/privacy cases; mandatory architecture 59/59 (82.23s). No own integration targets exist. The one scoped run exited 0, minimum monitored free 9.904 GiB against the unchanged configured 5 GiB floor; no cleanup/deletion or workspace/ignored gate. Current main 83402a04 is integrated. Fresh mini affected/platform proof is queued after push; the earlier e0ba3455 mini pass does not certify this repair, and Linux execution is not claimed.

### N16 Site Tags integration — 2026-11-27
Integrated main fae3c54a as requested by 15:22 NEXT. Three privacy-test conflicts were equivalent closed_access statements and main's improved filename diagnostic; retain main's comment/direct calls/diagnostic, preserving the document-close receipt and all plaintext assertions. Site Tags, retained-borrower ownership and HTTP lifecycle regressions are retained. Fresh combined local/mini proof remains pending; the previous seven-crate train is historical evidence only. Cap cea39581 is separately queued; no unrelated cache source is merged into this finding.

### N16 learning-main integration proof — 2026-11-27
Combined main ed38b167 at 208b2206 passed the scoped Windows gate: pinned fmt, all-target role-screen Clippy -D warnings (2m25s), role-screen library 125/125 (315.94s, zero ignored), architecture 59/59 (68.63s). One existing target, two jobs, incremental off; exit0, elapsed1206.5s, minimum free18.087 GiB versus configured5 GiB floor. Log: target/n16-learning-main-local.log. No full workspace, ignored test, cleanup or live data change. This supersedes the pending Site Tags local proof, but not fresh mini proof.
Before COMPLETE, current main advanced to 193dc97a with output/source mapping changes directly in role-screen and its ports. Integrated without conflict at 8c846998. The prior pass is retained as historical evidence; a single scoped check of this new source combination follows. Cap repair9a18bb85 remains queued; its exact-head mini result is not yet present. Queue stays at two; N19 checkpoint and later order remain preserved.

### N16 output-main closure — 2026-11-27
Combined output/source mapping main193dc97a at7e9d1836 passed pinned local Windows fmt; all-target role-screen Clippy -D warnings (1m11s); complete library131/131 (328.97s, zero ignored); architecture59/59 (68.54s). All four backend lifecycle cases passed, including exact durable stream equivalence and retained-borrower restart refusal. One scoped run, exit0,716.5s; minimum free17.767 GiB versus configured5 GiB. Log: target/n16-output-main-local.log. No own integration target exists; no workspace/ignored gate or cleanup.
Merged latest main18684c87 before handoff. Its only Rust delta since the checked combination is the independent HTTP sink error cause plus webhook integration fixture; it is outside role-screen's dependency closure. Other deltas are selector/research files. No N16 checked source, dependency, assertion or operating limit changed, so the completed local gate was not repeated. Fresh affected/macOS/platform integration proof is queued on the mini; prior train pass does not certify this head. Linux remains unclaimed.
## Result — idle laptop target cap (owner 2026-11-27 NEXT)
Cause: the laptop retained multiple branch/feature build artifacts without an idle deps cap; a whole-target cleanup loses warm output and local logs.
Changed: tools/trim_target.py reads existing max_target_gb plus typed target_cache keep/scan/deadline settings. Existing trim_build owner now shares its inventory and Cargo-compatible leases with recorded LRU deps eviction; original workspace-only cleanup behavior is preserved. No Rust build, dependency or product/data change.
Safety: native Windows process snapshot, Linux process names and macOS pgrep refuse active/unknown state; Cargo profile and trim locks cover eviction. Only this checkout target is accepted; links, swapped identities, unreadable state and infeasible budgets refuse. No live cache removal was run in this pass.
Proof: initial 15-case run caught four Windows DirEntry identity errors (device/inode reported zero). Full file identities are now captured under leases, retaining the unchanged identity refusal plus a same-length/timestamp replacement regression. Current component 16/16 (1.926s), four existing cleanup/budget consumers 4/4 (5.377s), and selector suite 23/23 (217.511s) PASS. The added registration test fails before the policy change (three missing-check assertions plus unknown new paths), then passes. Normal actual-diff preview selects 0 Rust, no web, and affected/build-tools/target-cache checks. Normal CLI --dry-run refuses with exit 2 while Cargo is present and removes nothing. Logs: target/laptop-cap-final.log, laptop-cap-consumers.log, laptop-cap-selection-before.log, laptop-cap-selection-after.log, laptop-cap-plan.log, laptop-cap-cli.log.
Gate: target-cache check registered in affected ownership data so the mini runs these tests for each relevant input. Rust, full-workspace, ignored and browser gates are outside this tooling change. Fresh mini proof pending; Linux/macOS native execution not yet claimed.
Tutorial: docs/tutorials/idle-build-cache.md; coord README invocation is filed with COMPLETE. Existing build caches and all data/WAL/credentials preserved.

### Idle cache cap macOS fixture repair — 2026-11-27
Exact cea39581 mini failure was the preserved legacy entry-point fixture: ROOT was injected as an unresolved TemporaryDirectory path while target_directory was resolved. macOS /var -> /private/var aliases selected the workspace-scope refusal before the intended protected-output diagnostic. Production ROOT is already canonical; neither production guard was changed. Canonicalize only that fixture root and keep every assertion. The exact failed method now passes locally (1/1, 2.046s, target/laptop-cap-canonical-fixture.log); other previously green tests were not blindly repeated. Current main ed38b167 is merged; no Python dependency or build-output policy changed. Fresh exact-head mini proof is required and queued after push; Windows alone does not certify this macOS repair.

### Idle target-cap current-main merge repair — 2026-11-27
Exact mini receipt for9a18bb85 is exit=conflict before testing. Latest17:43 NEXT names .github/affected.toml. Integrated main18684c87; only independently appended selector entries conflicted. Retained cap target-cache registration and all main connector-card, edge-profile and language-survey registrations; no selector code, policy owner or assertion removed.
Local focused Python3.13 PASS2/2 in16.522s: cap inputs select their executable check without Rust, plus the canonical normal-entry lock/protected-budget fixture. TOML parse and scoped git diff checks pass. Normal no-build card/edge preview selects5 direct/17 consumer crates plus affected/package/package-adapters checks, preserving main ownership. Log target/laptop-cap-main-merge-tests.log; preview target/laptop-cap-main-owners-preview.log. No Rust build, full suite, live target eviction, limit change or test relaxation. Fresh exact-head mini result remains queued, not claimed green.

## Result — N12 (BUILT; mini gate queued)
Cause: Index::search cloned text/version for every passage, sorted all matches, then truncated; concurrent Look searches entered blocking work without a search-specific admission bound.
Changed: bounded borrowed BinaryHeap retains at most min(requested,indexed) candidates, copies only winners, preserves exact scores/stable document-page-sequence ties, and skips embedding for zero/empty results. Public search callers unchanged; no dependency/engine edge added.
Settings: document-service startup captures positive searches/search_bytes from owned documents.toml (shipped2/4096, older files inherit shipped data); excessive runtime permit counts refuse before allocation. Existing index passage/dimension and caller result budgets retained.
Admission: normal Look validates limits and question bytes before queuing CPU work; full capacity returns TryLater. Short cleared/blank searches list without a permit. The blocking worker retains ownership after request cancellation until work actually finishes.
Old controls: exact f9901104 search/Look bodies with new fixtures fail zero-result embedding and both admission/cancellation tests (0/1 and0/2); restored fixed files byte-for-byte. Self-review also reproduced cleared-search refusal before its narrow correction (0/1). Logs target/n12-before-local.log and n12-blank-before.log; no assertion, budget or safeguard widened.
Local pinned Windows: two-crate fmt and all-target Clippy -D warnings PASS; complete libraries documents48/48(7.86s), screen133/133(252.57s), architecture59/59(68.62s), zero ignored. Final cleared-search correction: role fmt/Clippy36.44s and affected API/cancellation2/2(5.74s) PASS; unchanged full suites were not blindly repeated. No own integration targets exist.
Measurement:20 queries retain7 borrowed references at16/1024/8192 indexed passages (0.212/5.913/52.139ms total in controlled one-dimensional fixtures); four concurrent readers preserve identical winners. These are fixture timings, not plant latency claims or allocation-profiler measurements.
Tutorial: docs/tutorials/document-search-budgets.md; normal engine Look, actual blocking queue/cancellation and disposable sites. This is a read/allocation/admission change; sealed records, write approvals and source data remain unchanged.
Safety/load: constant configured concurrent search slots, question bytes refused before embedding, requested result bounds before dispatch, bounded retained candidates across index sizes, slot recovery after worker completion. Search remains a linear configured-index scan; direct pure-library callers still choose their execution context.
Gate: local logs target/n12-light-local.log, n12-runtime-local.log and n12-blank-after.log; exit0, minimum free16.312GiB versus configured5GiB. Cache dry-run removed0; no cleanup/new target/full-workspace/ignored gate or user data touched. Fresh affected/platform proof queued on mini, not claimed green.

## N18 current-main repair — runtime blocked by storage (2026-11-27)
Integrated main 3efc4e58 once. Preserved required prepare/begin/put/commit/rollback, main's mapping/preview/arrived paths and both task histories. Catalog inspection is an optional row-session operation implemented by Planned over the existing Driver; no raw SQL methods are restored on the transaction port.
Updated main's new Rows fixture to the explicit Driver/Parameters capabilities and naming-walk query helpers to Driver. Added a transaction-port catalog inspection regression including read-only and hostile-name refusal. No assertions, limits, data format or dependency rules were relaxed.
Diagnosed preflight: initial47 errors came from two new naming-walk helpers still bounded by the old combined Database; corrected those raw-driver bounds. Pinned six-crate fmt and all-target Clippy then PASS (122.2s, minimum5.883GiB; target/n18-light-resume.log).
Runtime attempt: one scoped six-crate own-target command was stopped during compilation by the unchanged configured5GiB floor at4.980GiB (exit75, target/n18-runtime-local.log). No test target results were produced; do not count the build as a pass. Doc compile-fail controls, new catalog test, own suites and architecture remain pending. Prepared source-extracted old/new interface controls in target/n18-interface-controls.py have not run.
No cleanup, deletion, extra checkout/target, user data or WAL change. Local WIP only, not queued or COMPLETE; resume the interrupted scoped proof after space is available, without repeating passed format/Clippy. Prior candidate evidence remains historical, not current-head runtime proof.

## N18 resource recheck and partial runtime proof — 2026-11-27
The other Cargo build finished, idle-cache dry-run passed without eviction, and5.938GiB free exceeded the unchanged5GiB floor. Resumed only pending runtime work in the same target; passed fmt/Clippy were not repeated.
Six-package test compilation completed (4m51s); role-rules60, SQL library40 and its integration targets passed: 124 tests total,0 failures/ignored. This includes the new transaction-port catalog regression, capability checks and the existing10,000-row replay/readback/refusal case. Exact completed binaries/summaries saved in target/n18-completed-targets.json; log target/n18-runtime-resume.log.
At the start of MySQL's12-case installed conformance target, free space fell to4.990GiB and the guard stopped its owned tree (exit75). No MySQL conformance success is claimed. Remaining native conformance targets, SQL documentation/source-extracted interface controls and architecture have not completed; N18 stays local, unpushed and unqueued.
No cleanup, deletion or limit change. On a meaningful resource recovery, preserve the six-package feature union/artifact inventory and execute only interrupted/unrun targets; do not repeat the124 successful cases or preflight. The source checkpoint remains ff2a2898; this append changes evidence only.

## N18 qualified local proof — 2026-11-27
Source: ff2a2898, unchanged through local evidence checkpoints; integrated main3efc4e58 once and retained newer catalog/preview/readback/mapping behavior. Required transaction operations and explicit parameter capability remain separate; no new dependency, setting, format or vendor switch.
Preflight: six-crate fmt and all-target Clippy -D warnings PASS122.2s after diagnosed raw-driver naming-walk bounds. These passed checks were not repeated after resource recovery.
Runtime:176 distinct tests PASS (role/SQL124 plus remaining native52),0 failed;6 pre-existing real-server cases stayed ignored. All four production native consumers passed their installed simulator contract/replay/hostile/lost-confirmation paths. The10,000-row independent readback case and the new catalog-port regression passed.
Compile proof: both documentation examples PASS; source-extracted actual old Database admits empty/missing-rollback implementations (exit0), current trait rejects both with E0046. No whole-old-crate build claimed. Architecture PASS59/59. Logs target/n18-runtime-resume.log and n18-remaining-local.log; control stderr/progress retained.
Resource handling: prior runtime stops at the unchanged5GiB floor remain recorded. Owner then authorized cleanup: guarded idle trim removed8290964784 logical bytes of old audit deps entries, free12.283GiB,15 unfinished harnesses restored byte-identically. Retained binaries ran only unfinished targets;124 successes were not replayed. Final remaining run2394.2s, minimum8.962GiB, no full-workspace or explicitly ignored run.
Fixture note: existing Python simulator wait_closed emits reset-on-close tracebacks during injected transport-loss scenarios; assertions and process exits passed. No callback suppression, test assertion, budget or protocol behavior was changed to hide them.
Tutorial: docs/tutorials/database-capabilities.md; normal installed driver paths were exercised against disposable simulators. No operator layout change. Windows proof is local; current-head affected/macOS gate is queued after push, Linux/live database/hardware proof is not claimed.
Next: newest Storage review fix (near-limit incompressible raw fallback), then N06 cancellation. Do not re-merge unrelated moves of main or rerun passed local gates without an actual new failure/conflict.

## N18 qualified main integration (2026-11-28)
Status: BUILT; pushed/refiled for the mini's current combined affected/platform proof, not reviewer DONE.
Source: qualified Rust tree46043908; merged origin/mainf8cbeaa9 into00bcdaa6. This final metadata amendment changes no Rust/config/profile bytes from that tested tree.
Merge: both task-history append conflicts retain N18 and main's N19/N06 records. N18's result stays with its own records, avoiding another competing N06 EOF append. No Rust conflict or manual Rust edit.
Integration delta: three SQL paths gain main's folded-record validation, fail-closed history selection and regression, plus the row's new test field (116 insertions/2 deletions). Database/Driver/Parameters bodies remain byte-identical to00bcdaa6.
Windows preflight: six-root fmt --check PASS; six-root all-target Clippy -D warnings PASS3m48s. Existing formatting proof was not replayed; all required native/role implementations compile in the new composition.
Current runtime: SQL all-targets65/65 PASS,0 failed/ignored, including the new fold receipt/evidence/no-history/replay/refusal case and10,000-row delivery/catalog recovery case (199.94s). Both compile-fail documentation examples PASS; architecture59/59 PASS47.16s.
Scope: the unchanged native/role runtime112 cases are historical from the prior176-test qualification, not falsely labelled current-composition runs. Only the integrated SQL behaviour was retested; the full current dependent closure remains mini-owned.
Gate: target/n18-integration-local.log/.exit and stage receipts, exit0,867.1s, minimum free7.406GiB against unchanged5GiB floor. No failed test, retries, full-workspace or explicitly ignored run; no source/dependency/policy change to pass.
Selector preview: tools/affected.py --list --base origin/main PASS;16 files,6 touched roots,10 affected crates plus selector check, no web checks. Broader affected proof is queued on the mini, never a local whole-workspace run.
Resources: disk recovered before the gate; own target was unlocked. Global Cargo correctly refused idle trim, with no deletion or safety bypass. Existing audit target/jobs2/incremental0/Python3.13/Docker-test-disable settings reused.
Tutorial remains docs/tutorials/database-capabilities.md; recorded prior simulator workflows preserved. No new operator action, UI/layout/format/approval/WAL change from this merge repair.
Limits: current Windows integration proof only; full10-crate/macOS check queued, Linux/live database/hardware proof unclaimed. Next saved advisory migrations; no builder-created waiver.

## N19 — integrated candidate (2026-11-27)
Finding: typed setup lists must come from package declarations, independent of wording and empty defaults; previous mini failure was a missing engine-API match arm.
Change: integrated main 7cc58710 once; code merged automatically, retained both task histories. Declared string/object lists, host validation, strict browser decoding and unchanged object bytes remain the scoped fix. No new layout, dependency or vendor switch.
Local proof: pinned fmt and all-target Clippy for adapter-contract, engine-api and front-door PASS; web typecheck/lint PASS; three focused Vitest files PASS 45/45; own Rust targets PASS 120/120 and architecture PASS 59/59, no ignored tests. Log target/n19-combined-local.log; one run, 727.1s, minimum free 5.963 GiB, no cleanup.
Old-code proof: the previous decoder fails the normal setup-form regression; current same test refuses mixed elements, retains the draft and submits corrected CRLF input canonically. Existing host tests cover malformed/oversized/control/duplicate input and exact large-integer object bytes.
Mini: queued after push; cross-platform affected gate and browser acceptance still pending. Local front-door build intentionally had no web/dist; the real listener and form component tests passed, but this is not an embedded-browser acceptance claim.
Tutorial: docs/tutorials/typed-list-settings.md updated to the current scoped-local/heavy-mini policy. UI inventory/React/composition rules retained; UX search data file is absent, so existing approved inline-validation guidance was used, not generated design advice.
Next: fix the newly observed Storage selector refusal before N18; no repetition of the passed runtime gate for a selector-only repair.

## Result — N06 pending-seal cancellation follow-up (2026-11-27)
Status: BUILT; local closure passed, broader affected/platform proof queued on the mini after push.
Commit: this closure commit on main-work/n06-job-admission; main cee210c5 integrated once before editing (no conflicts).
Cause: submit_reporting admitted Queued work before awaiting its audit receipt, but only explicit errors withdrew it; dropping that future leaked its configured job place.
Changed: borrowed PendingJob guard withdraws on cancellation/error until spawn_blocking owns the work; handoff disarms it synchronously. Existing jobs limit, active handles, finished-order reaping and ownership checks retained; no new dependency/setting/platform branch.
Old-code control: current-main cee210c5 with the new cancellation test fails at the exact leaked-place assertion (left1/right0), 0/1, log target/n06-cancel-before.log; production was unchanged for that control.
Regression: a one-place normal submission with a held audit receipt refuses a second request; cancelling the first releases capacity; a late acknowledgement cannot execute it; the next request completes exactly once. False/closed receipts release the place and execute nothing.
Local pinned Windows: fmt --check PASS; all-target role-screen Clippy -D warnings PASS (4m56s); complete library135/135 PASS (742.85s); architecture59/59 PASS (152.70s), zero ignored. No own integration target exists.
Gate: target/n06-cancel-local.log and .exit, exit0,1613.8s, minimum free5.347GiB versus configured5GiB; one existing target, incremental off, two jobs, Docker tests disabled. No full-workspace/Cypress/ignored gate or repeated passing suite.
Affected preview: four paths select role-screen and bin plus selector checks; no web checks. Full dependent-crate/platform proof remains the mini queue's job, not a local claim.
Safety/load: unchanged existing running-at-capacity, oldest-terminal reaping, restart, cross-caller opacity and hostile real-door tests passed in the same library run. This changes admission ownership only, not WAL encoding, approvals or adapter execution.
Tutorial: docs/tutorials/pending-change-cancellation.md; commands exercised within the same full library run, using disposable sites and no live device writes.
Limits: deterministic engine-future cancellation reproduced on Windows; no manual browser/socket-disconnect or real PLC action exercised. Linux/macOS runtime proof remains unclaimed pending platform checks; reconciliation is still required after an unknown accepted outcome.


## Result — N06 held-audit fixture ownership repair (2026-11-28)
Status: BUILT; exact candidate queued for mini qualification after push, not platform/reviewer DONE.
Commit: this fixture-repair commit on main-work/n06-job-admission; main6c830269 integrated before edits.
Cause: screens-prepare upgrades its Weak to a strong Ports owner through prepared(); screens-rule-waits may also borrow it. Startup promises no exclusive owner, so the fixture's immediate Arc::try_unwrap races legitimate workers; recreating the Arc also invalidated their old weak references.
Changed: inject the access-log constructor before Arc/worker startup. Production still uses AccessLog::start; the fixture uses its original jobs-sized channel. Both regression assertions, normal workers and cancellation guard are unchanged; no sleep/retry, setting or dependency added.
Old-failure evidence: reviewer reproduced both tests three times in a clean mini checkout at cc523382 and later main. Owner paths above are traced in start_with; the old timing failure was not independently forced on Windows.
Windows proof: scoped fmt --check PASS; all-target role-screen Clippy -D warnings PASS (3m18s); own library137/137 PASS first execution (398.36s), including both cancellation/refused-or-closed-seal regressions; architecture59/59 PASS (84.86s). Zero ignored; no own integration target exists.
Gate: target/n06-fixture-resume.log/.exit, exit0,1551.6s, minimum free5.442GiB against configured5GiB. The earlier dependency-build attempt stopped at the disk floor before tests (exit75); its target/n06-fixture-local.log is retained, not relabelled green. No completed stage was repeated after the resume passed it.
Resources: guarded own-cache reclamation freed1275008377+2274306136bytes; all process/lease/path checks retained. Six unfinished advisory binaries restored byte-identical; no source/WAL/credentials/proofs/other lane output deleted. One-off cleanup settings stay untracked; checked-in budgets unchanged.
Safety: the full library covers capacity, running ownership, stale/cross-caller requests, audit refusal and hostile inputs. This repair changes fixture construction, not command execution or WAL encoding. Tutorial remains docs/tutorials/pending-change-cancellation.md; no new operator action.
Limits: Windows native proof only here; macOS/full affected proof queued, Linux and manual browser/socket-disconnect proof unclaimed. Existing optional missing-web-assets build warning remains; no UI assets or screen were changed or tested.


## Integration checkpoint — identity verifier (2026-11-28)
Main eefdfffc integrated into29f14320 before qualification. Both actual conflicts preserve both sides: RSA fixture plus output-mapping dev dependencies, and verifier repair plus full main audit history. No manual verifier Rust or acceptance change; CAS/RAII/MSRV repair retained. Tutorial now reflects current scoped-local/heavy-mini policy. This is an unpublished, unqualified integration checkpoint; current fmt/Clippy/own runtime/architecture proof and the full affected/platform run remain pending.

## Result — identity verifier integration qualification (2026-11-28)
Status: BUILT for the verifier/deprecation repair boundary; full affected/platform and reviewer proof queued after push, not browser-login completion.
Commit: this integration candidate on main-work/identity-verify, with main eefdfffc merged into29f14320 once before qualification.
Cause: fetch_update is deprecated on pinned Rust; try_update violates declared Rust1.89. Existing29f14320 CAS/RAII repair retained exactly, without a lint suppression, higher MSRV or changed admission/claim acceptance.
Integration: both actual conflicts retain RSA fixture and output-mapping dev dependencies, plus both audit histories. No manual verifier Rust change; tutorial now states current scoped-local/heavy-mini policy.
Windows proof: front-door fmt/all-target Clippy -D warnings PASS; complete own library66/66, web-fresh target4/4 and architecture59/59 PASS. Total129 first-execution tests, zero ignored; no full-workspace gate or advisory306 replay.
Concurrency: synchronized16 callers hold exactly3 slots until release; busy refuses without consuming a challenge. Existing replay has one winner, signed512-token load remains bounded, and stale/rewound clocks cannot revive trust or challenges.
Security: real signatures, issuer/audience/nonce/claim shape, duplicate/deep/oversized input, private/ambiguous JWKS, cross-issuer identity and unmapped-role refusals run through the verifier. Errors never echo the token; provider names/groups grant no roles.
Receipt: target/identity-verify-local.log/.exit and progress JSON, exit0, minimum free6.500GiB; pinned toolchain, incremental off, two jobs, Docker tests disabled and existing target reused. No cleanup during the gate.
Scope: no provider HTTP/key discovery, browser callback, session issue/revocation, bearer acceptance, sealed-login audit or command approval added; those remain later slices. Existing real TLS/login/front-door and reaping tests passed in the same own suite.
Mini: selector10 own paths/130 affected because direct external dependency edges changed; no web source edits/checks. Heavy dependent and macOS/Linux proof belong on mini; only Windows runtime is claimed here.
Tutorial: docs/tutorials/work-account-verification.md; its signed fixtures ran within the own suite. A production identity provider and browser login were not exercised or enabled.
Next: assigned identity-code-flow after this handoff; advisory e7db772b stays independently queued with reviewer-owned exception QUESTION unanswered and no waiver applied.


## Integration checkpoint — identity code flow (2026-11-28)
Qualified verifiera0e8b47a (which includes main eefdfffc) integrated into715ef329 before qualification, without a merge conflict. Verifier acceptance/CAS repair and both histories retained; no manual flow Rust change. Code flow directly adds URL, so its workspace minimum reuses the qualified2.5.9 security fix rather than adding known-vulnerable2.5.8; no other advisory migration/exception is pulled in. Tutorial follows current scoped-local/heavy-mini rules. This local checkpoint is unqualified until its current scoped gate passes.

## Result — identity code-flow integration qualification (2026-11-28)
Status: BUILT for the injected code-flow coordinator; dependent/platform/reviewer proof queued after push, not exposed browser login or production SSO completion.
Commit: this integration candidate on main-work/identity-code-flow; qualified verifiera0e8b47a/main eefdfffc merged into715ef329 without conflict before qualification.
Changed: retained flow/verifier Rust acceptance and repaired CAS admission unchanged. The new direct URL dependency now uses central patched minimum2.5.9 and form_urlencoded1.2.3; no unrelated advisory migration or exception. Tutorial follows current local/mini policy.
Windows proof: front-door fmt/all-target Clippy -D warnings PASS; complete own library72/72, web_fresh4/4 and architecture59/59 PASS first execution,135 total/zero ignored. New flow and retained verification tests ran together because cancellation/error integration shares that boundary.
Walk: signed peer decodes the actual exchange form, checks callback/client/PKCE and returns only a configured local person/role once. Authorization URL omits verifier/browser secret; no provider token becomes an API credential.
Failure/security: wrong browser/state/provider, expiry, hostile/oversized codes, malformed/oversized/late responses and unavailable/hung exchange refuse; cancellation consumes the admitted attempt and releases capacity, never retries a code. Busy preserves another attempt and full tables never evict.
Bounds: shared deadline helper, captured data limits, owned pending state and RAII nonce cancellation reused; expiry/drop releases both tables. Public ports enforce transport read/TLS/redirect/proxy/retry obligations; no HTTP transport implementation is claimed.
Receipt: target/identity-flow-local.log/.exit/progress JSON, exit0/min5.287GiB. Pinned toolchain, incremental off, two jobs, Docker disabled and same target; busy cache maintenance refused without bypass, no cleanup during the gate.
Scope: no real provider/account/plant, public login route, network discovery, actual secure-cookie boundary, session issue/revocation, sealed-login audit or command approval implementation. Existing local sign-in remains unchanged; optional missing-web-assets warning is not UI acceptance.
Mini: heavy affected/platform closure queued, never local full workspace/ignored gate. Integration changes only the owned Rust/config/tutorial/task paths and central patched URL minimum; no web screen/source work.
Tutorial: docs/tutorials/work-account-code-flow.md; simulated signed walk ran inside the own library suite, alongside verifier replay/capacity/hostile/clock and existing TLS/login/reaping tests.
Next: review/mini results and outstanding advisory policy decision first; electrical-export-reader research then PI profile follow the assigned order. Queue cap3 retained.
## Result — dependency maintenance candidate (2026-11-28)
Status: locally qualified migration candidate; not overall BUILT while cargo-deny needs reviewer decisions and full affected/platform proof is pending.
Commit: this candidate on main-work/advisories, base f2abf846; latest lane instruction defers another main merge until a real integration conflict/failure.
Changed: URL2.5.9, Parquet60.2, Ratatui0.30.2, MySQL0.37.1; unused textarea removed. Four direct Chrono consumers now use time through existing neutral calendar utilities and adapter-owned formats; SDK code/pins unchanged.
Compatibility: public counterfactual91/91 matches (diagnostic only); production goldens cover leap fractions, negative/expanded dates, PostgreSQL wire microseconds, exact TDS fractional/offset/null/refusal text and original MTConnect timestamp evidence.
Regression: Ratatui required a static border lifetime and infallible preview-backend handling; changed row-margin painting failed the committed snapshot. One row-height correction restores old text/styles; no snapshot or expectation changed.
Windows proof: nine-root fmt/all-target Clippy -D warnings PASS; libraries90 and integrations157 PASS, including independent DuckDB2.0 readback and 10,000-row delivery; architecture59 PASS. Total306 unique passing tests;14 existing live-server tests ignored, never run.
Receipts: target/advisories-date-api-fix-local.log, advisories-upgrades-examples-local.log, advisories-row-style-local.log, advisories-runtime-resume-local.log, advisories-architecture-local.log. Completed stages retained across exact API/style corrections and disk recovery.
Policy: cargo-deny still FAIL3 (RUSTSEC-2026-0543, RUSTSEC-2025-0134, RUSTSEC-2024-0449); bans/licences/sources PASS. URL/Parquet/paste findings clear; no new ignore or exception applied.
Remaining parents: Chrono only Arrow/Parquet and pinned async-opcua0.19; rustls-pemfile only rumqttc0.25.1; unsafe-libyaml through serde_yaml required by pinned async-opcua-core0.19. No first-party direct Chrono dependency remains.
Decision requested: reviewer-owned external-only exceptions through2027-02-15, removed when upstream date/PEM/YAML paths move to maintained handling. Proposal only; no builder approval or blanket claim that upstream paths are unreachable.
Resources: guarded own-cache dry/apply reclaimed1945482047 then2272418258bytes; saved binaries/logs retained. Architecture compilation alone stopped at configured5GiB floor (exit75), resumed after external recovery, then passed; no completed application suite replayed for that stop.
Mini/platform: selector selects130 crates for manifest/lock changes; heavy closure belongs on mini, never laptop. macOS/Linux and live DB/TLS runtime unclaimed. Intentional-disconnect simulator teardown emits WinError64/10054 traces; contract assertions pass.
Tutorial: no new operator action; existing adapter configuration, formats and workflows preserved. Next: reviewer exception decision/full affected result, then assigned identity items.


## Result — approved external advisory policy closure (2026-11-28)
Status: BUILT; exact branch requeued for mini/reviewer acceptance, not merged or risk-free.
Commit: this policy follow-up on main-work/advisories; qualified Rust candidate e7db772b is unchanged.
Authority: reviewer 06:21 decision on coord approves exactly Chrono0543, PEM0134 and YAML0449 external paths through2027-02-15; no builder-owned waiver.
Changed: three ignores and matching dated entries name versions, upstream paths, removal conditions and reasons. Existing tools/checks.py security entrypoint checks full-feature resolved paths before cargo-deny.
Guard: refuses all direct workspace normal/build/dev/target/renamed edges to covered crates, other upstream parents/versions and direct serde_yaml bypass; all boundaries come from policy data, no vendor logic in the checker.
Regression: four new tests fail on old code (missing checker); final entire check-accounting suite10/10 PASS. Missing graph, incomplete roots, malformed paths, version changes, extra upstream shortcuts and direct workspace aliases are refused.
Actual graph: locked all-feature metadata passes;12 in-memory direct workspace injections (three dependency kinds across four protected crates) refuse. No manifest, SDK, WAL, credential, runtime limit or Rust source changed in this follow-up.
Scan: pinned cargo-deny0.20.2 check exit0 in25.45s: advisories ok, bans ok, licenses ok, sources ok. Remaining upstream risks are accepted temporarily, not patched or declared unreachable.
Proof: target/advisories-approved-policy-scan.log/.exit; advisories-policy-final-checks.log; advisories-policy-direct-probe.log. Prior nine-root fmt/Clippy and306 unique Windows Rust tests remain valid and were not replayed.
Selector:27 changed paths/130 affected plus check-accounting, no web; heavy dependent/platform gate stays on mini. No new local build; unchanged Rust scope does not require another local architecture compile.
Resources: configured idle-cache dry run removed0bytes; current storage stays near5GiB. No retention bypass, source/data/proof cleanup or extra target was used.
Tutorial: nothing new to operate; this changes contributor dependency policy only. Live DB/TLS and Linux/macOS runtime acceptance remain as recorded in the prior candidate.
Next: exact-head mini scan/affected result and reviewer merge; identity branches already mini-green await daytime security read. Electrical reader research is filed on coord64d752b4 before implementation; PI profile follows.


## Result — advisory current-main refresh (2026-11-28)
Status: BUILT integration refresh; fresh combined mini acceptance pending, not merged.
Commit: this merge on main-work/advisories; origin/main f5b3cb76 integrated once as explicitly requested by NEXT6da5eef0.
Integration: automatic merge, zero conflicts/manual resolutions; retained both audit histories and the advisory timestamp migration alongside the already-merged SQL capability split. No manual Rust or web edit.
Existing mini: all130 crates and check-accounting PASS at f40d099f (parentsae96882a/6da5eef0), accepted in the newest NEXT. Approved exception scope and dependency scan stand.
Tree proof: reconstructed merge-tree(ae96882a,6da5eef0) differs from this index only at the six already-merged Model Languages web files. Every non-web byte, Rust test, dependency/lock and policy/checker is identical to that accepted tree.
Proof: target/advisories-refresh-tree-proof.json records both exact tree IDs and the six paths; final Result text is the only additional difference made after that comparison.
Scoped check: native-postgres cargo fmt --check PASS; no compilation or failed gate. No repeated306-test local Rust suite or130-crate laptop run; current Rust bytes retain the mini proof.
Resources: C:4.93GiB below configured5GiB warm floor, guarded dry run removed0bytes. No new checkout/target, manual retention override or data/WAL/proof deletion.
Mini: retain the same advisory queue line at the new head for the requested fresh combined check; identity branches remain mini-green awaiting daytime security read.
Scope: approved external exceptions still expire2027-02-15; no broadened path, first-party exemption, new dependency or active risk claim. No new operator action/tutorial.
Next: fresh mini/reviewer acceptance, then electrical reader and PI profile work from their filed research; no fourth queued branch.


## Result — coupling ratchets and source-read audit (2026-11-28)
Status: BRIEF; first candidate implemented, Rust/mini qualification pending; not BUILT.
Authority: newest audit NEXT11:43 prioritizes main-work/audit-coupling over reader/PI and freezes document/model consumer files.
Changed: two architecture tests share tools/coupling.py, no dependency added; package/seed/profile data supplies names, not a test vendor list. Actual production modules are followed, test-support excluded, all platform branches scanned conservatively.
Baseline:58 exact vocabulary places/73 occurrences and77 discriminator places/86 occurrences, individually reasoned. Includes immutable wire tags and verified homonyms, not a claim all are design defects; frozen entries stay reviewer-owned.
Ratchet: new place/count growth fails; stale entries must shrink with removed code; Git history rejects exception growth even after commit. Discovery exclusions cannot silently grow.
Local proof:27 focused checker tests and25 selector tests PASS, including new package/seed/Unicode names, multiline/reversed/raw/escaped words, result_kind, typed-enum guards, module cfg/path boundaries, committed-policy growth, shallow-history refusal, CRLF and5,000 comparisons. Rust architecture wrappers not run locally.
Read-path table: all13 leads reported on coord4d7ee7ce,11 fixture-only plus1 existing debug-only fallback plus1 real offline benchmark CLI default. No collector release fallback found among these leads.
Fix: benchmark command requires explicit --root before reading; fixture helper/callers preserved. Main parser and real-binary missing/selected-root regressions written; no claimed execution yet. Existing dictionary tutorial command corrected.
Tutorial: docs/tutorials/coupling-ratchets.md. New checks are read-only; syntax/token guard is not a Rust type checker or macro expander. No WAL, data, credential, adapter or engine dependency changed.
Mini: initial guarded candidate needs the existing reader slot exchanged under explicit priority, never a fourth queue entry. No cold laptop build or full-workspace test.
Next: exact guard/benchmark Rust gate, then smallest-crate reductions. Reader6611c144 red (Copy clones, serialized-width PREFIX classification) is explicitly deferred by the newest NEXT; not hidden or marked complete.


## Checkpoint — coupling current-main refresh (2026-11-28)
Status: BRIEF; local integration/reduction checkpoint, not BUILT or a qualified mini candidate.
Authority: reviewer13:58 NOTE; main f4f5ae84 merged atffbeb849 with no conflict/manual frozen-source edit.
Scan:57 vocabulary places/72 occurrences after main; original77 discriminator places/86 occurrences, two comparisons relocated unchanged from proposed to item_matches in reviewer-owned filing.rs.
Reduction:remove the disappeared filing Dexpi exception; label frozen exceptions Claude (reviewer-owned). Smallest independent discriminator cleanup uses BusinessObservation::NAMES in the index filter instead of copying the English name; remove that exact exception too.
Regression:read-only source counterfactual proves original inspect.rs fails the reduced policy and new file passes. Global policy ratchet PASS with removals only; existing cold/warm index, casing, paging and saturation tests remain the native behavior proof owed on mini.
Local:three-root fmt --check/diff --check PASS;actual vocabulary guard PASS57 places/72 occurrences;actual discriminator guard FAIL only the two new and two stale reviewer-owned locations. No Rust compilation/test/Clippy, ignored suite or repeated full gate.
Blocker:strict exact-owner guard refuses the two new item_matches locations and two stale proposed locations. QUESTION filed coordbf2fad92:reviewer clears owned comparisons or specifies an explicit reviewed relocation mechanism. No baseline growth, history reset, guard bypass or frozen-source edit.
Delivery:local checkpoint only; previously pushed3b32a4e5 retained;coupling queue held for the known current-main failure,identity heads stay queued. Do not push a known-red guard or claim previous mini proof for this current-main tree.
Tutorial:existing coupling-ratchets.md still applies; no new operator behavior, data format, WAL or secret change. Reader remains deferred and must reconcile main Finding.relation/version5 before resuming.


## Result — approved coupling relocation and retained reduction (2026-11-28)
Status: BRIEF; locally verified current-main candidate,mini/native proof pending,not BUILT.
Authority:17:11 ANSWER bf2fad92 explicitly approves Claude's two existing filing.rs owner moves;17:21 requires technical decisions without routine questions. Saved f05fc719 retained and main32b81fb3 merged atd13d72b8 before checking.
Changed:exact instrument/machine entries move proposed->item_matches with same path/value/count,Claude label;no frozen source edit. Initial coupling-moves.toml receipt records that decision and is immutable under full Git history;any later receipt extension/edit/deletion refuses,including after commit.
Guard:unrelated location/word/count growth still fails,removed couplings cannot return,discovery exclusions stay fixed. No general relocation pattern or blind exemption. Previous independent base RecordKind::NAMES cleanup and vanished Dexpi exception removal remain.
Checks:final30 checker tests PASS3.650s,including malformed/ambiguous receipt refusal;actual committed receipt/history ratchet PASS. Two initial helper errors corrected(eager shallow-history validation;committed fixture root),original assertions retained.
Actual source guards on main d9a1f406 merged at1a5f4284:vocabulary PASS57places72occurrences;kinds PASS76places85occurrences.Three-root fmt/diff PASS. Selector13paths/3roots/15affected,external affected+coupling,no web. Final shape-only hardening rechecked actual receipt without repeating unchanged Rust/source scans.
Runtime:Rust architecture wrappers,base index tests,benchmark CLI and platform closure remain due on mini;do not equate lexical checker proof with native behavior. No laptop build/test/Clippy,ignored suite or full-workspace gate.
Tutorial:coupling-ratchets.md explains exact receipt and refusal;13-row source-read table remains filed on coord4d7ee7ce. No data/WAL/credential/dependency/adapter encoding changed.
Handoff:port candidate15f19777 remains first priority/queued;add only this second own branch after local proof. Retire no other lane's queue item or running build. Native proof/deployment limits remain honest.
Next:any fresh port red first,then exact mini/reviewer closure and further smallest-crate reductions outside frozen document/model code. Identity heads are confirmed PASS and superseded by reviewer proof/identity-on-main.
## Result — shared build-host network admission (2026-11-28)
Status: candidate implemented; exact mini/native-webhook proof and two-lane adoption pending, not port-fault closure or BUILT.
Cause evidence:mini17:11 reports client EADDRNOTAVAIL at deliver,not bind. Existing fixture shares one bound receiver across50child processes;runner CHECKQ_SHARE permits simultaneous affected runs. Actual TIME_WAIT occupancy/which other suite held each port was not captured,so no measured census or leak claim.
Decision:one configured host-user OS lease around all network-capable affected phases;fmt/Clippy remain parallel. Existing smoke.storage lease reused,no dependency/new engine edge. Both checkouts must use this gate and the same path before concurrent acceptance.
Settings:tools/build-budget.toml[test_resources] owns absolute shared lock path,admission deadline,poll interval,parallel-step names. File is never unlinked;busy admission waits once,budget/config/path/permissions failure refuses before command execution;failed commands never retry.
Regression:14 real-process/fixture controls PASS in3.656s;actual pre-fix32b81fb3 driver fails the same concurrent-admission assertion. Two checkout directories,parallel compilation,failed command executed once,exception/cancellation/killed lease owner,100same-inode admissions,invalid/linked/inaccessible path and deadline refusal covered.
Associated proof:54 Python tests ran in344.806s,53PASS/1existing Unix-only build-budget lock case skipped on Windows;new14control gate subsequently PASS after tightening append-count evidence. No completed selector/build preflight suite repeated.
Scope preview:6files before Result,1touched/affected crate native-webhook;external affected,build-tools,target-cache,test-resources;no web. The offending50-round,encrypted-value and evidence tests are byte-identical to main;no test count,assertion,parallelism or operation timeout was widened.
Local gate:Python checks and diff --check PASS;no Rust source changed or laptop Cargo build/test/Clippy run. macOS/native webhook and Linux runtime acceptance remain unverified until mini/platform receipts;old results are not recycled.
Tutorial:docs/tutorials/shared-network-checks.md,parking-place analogy,exact disposable command,expected refusal/waiting and deployment limits. No plant/WAL/data/credential path changed;network state/capacity of product not altered or benchmarked.
Handoff:queue this scoped candidate after push;retire old passed identity queue heads now superseded by reviewer-owned proof/identity-on-main77beb34a. Original drawing-engine run not repeated;drawing-preview remains reviewer's follow-up.
Next:port mini result/adoption first,then exact approved Claude-owned coupling relocation at saved f05fc719 and requeue. No further technical QUESTION required under17:21 restart rule.
## Result — identity header compatibility refresh (2026-11-28)
Status: implemented review correction; mini qualification pending, not a new green or browser-login completion.
Authority: audit NEXT12:45; main e7053b8c merged at00cfcc4b, only report-file conflict retained both complete histories.
Cause: Header deny_unknown_fields rejected harmless non-critical metadata such as legacy certificate thumbprints before signature verification.
Fix: retain typed alg/kid/typ and ignore opaque extension values; reject presence of crit/b64/jku/jwk/x5u/x5c, including null. Keys and algorithm still come only from captured trust, not token metadata.
Tests added: six separately named signed provider-shaped accept/refuse controls; refusal covers all six forbidden names and b64 true/false/null. Existing fixture signer reused, no account/key/network dependency.
Further controls: duplicate known headers still refuse, altered ignored metadata without a new signature refuses, header subjects/roles cannot grant identity, ignored metadata byte/depth limits still refuse, and a refused attempt remains consumed.
Local checks: touched-root fmt --check and diff --check PASS. Rust tests/Clippy/architecture and affected/platform proof NOT RUN locally under09:20 no-cold-build exception; queued on mini in existing slot.
Tutorial: docs/tutorials/work-account-verification.md updated; primary protocol/provider references, synthetic shape labels and no live-provider claim. No new engine dependency, operational literal, permission or default activation.
Next: merge current main and this correction into identity-code-flow, refile both exact heads. Coupling3b32a4e5 first guard/table stage remains queued; reader red remains reviewer-deferred.


## Result — identity code-flow review refresh (2026-11-28)
Status: integration correction implemented; fresh mini qualification pending, previous green is not reused for this changed tree.
Authority: audit NEXT12:45 after coupling first guard/table handoff; existing branch/queue slot retained.
Main: origin/main e7053b8c merged at445fcf58. Cargo.toml conflict retains main time and patched URL; lane conflict retains both histories. Index proof:all131 changed paths belong to incoming main,127 parent-identical plus2 exact reproducible automatic combinations and2 named conflicts, no unrelated web edit.
Verifier: merge d5995a52 reuses the one shared header correction and all eight signed-fixture controls. Flow's fixture visibility, PKCE/browser binding, one-use admission, cancellation and deadline paths preserved; only report conflict retained both histories.
Local: touched-root fmt --check and diff --check PASS; affected selector preview recorded, no heavy gate or laptop cold build. New Rust tests/Clippy/architecture/platform acceptance queued on mini, not claimed executed.
Tutorial: work-account-code-flow.md points to shared header acceptance/refusal controls; no provider HTTP transport, login route, real account or browser-session claim.
Next:fresh mini/reviewer receipts for both identity heads and coupling3b32a4e5; coupling reductions continue smallest crate first, frozen document/model consumers remain reviewer-owned. Reader red retained backlog.


## Result — portable network admission test errno (2026-11-28)
Status: exact macOS fixture correction implemented;fresh mini confirmation pending,not overall port-fault closure.
Cause:the budget control injected BlockingIOError(11). On macOS11 is EDEADLK while errno.EAGAIN is35;the gate correctly propagates that unrelated error instead of waiting. Windows passed because its EAGAIN equals the fixture's copied value.
Fix:fixture imports errno and injects errno.EAGAIN;the unrelated IO error fixture likewise uses errno.EIO. Native production handler,14test assertions,count,admission deadlines andoperation retry policy unchanged.
Evidence:reviewer exact15f19777 traceback plus Apple's darwin-xnu bsd/sys/errno.h (https://github.com/apple/darwin-xnu/blob/main/bsd/sys/errno.h). No native macOS failure reproduced on this Windows host;the same14controls run locally and then on mini.
Integration:main09d37c34 merged before COMPLETE;single audit-history conflict retains both histories,all40pre-edit staged paths verified incoming-main. No manual web/productRust edit or dependency change.
Local checks:requested14process controls PASS3.424s and diff --check PASS;receipt target/port-errno-controls.log. No repeated54test preflight,widegate,ignoredtest or laptopRustbuild.
Tutorial:existing shared-network-checks.md command and behavior unchanged;no new operator step. No data/WAL/credential/cache deletion.
Handoff:requeue repaired port head first andcarry exactcorrection into coupling;samelease andboth-live-worker adoption requirement remains. Native/webhook/Linux/macOSacceptance not claimed until receipts.

## Result — coupling CLI callers and canonical workspace paths (2026-11-28)
Status: BRIEF; repair candidate, native mini qualification pending, not BUILT.
Cause: existing generate/score integration callers omitted the newly required --root; scanner compared alias-rooted source paths with a resolved workspace. Exact mini diagnostics recorded on coord53d9a420.
Fix: both existing benchmark invocations pass their fixture root and run from a disposable working directory; every byte/profile assertion remains unchanged. No implicit checkout fallback restored.
Fix: canonicalize the scan root and re-anchor manifest-relative source paths to that same workspace before module discovery. Both lexical and resolved containment guards remain; external module paths still refuse.
Regression: synthetic directory-alias control failed on the old scanner with the exact workspace-escape error, then passed; new resolved-symlink escape control refuses. No OS privileges or skipped test required.
Local: all32 checker controls PASS3.839s; actual vocabulary PASS57places/72occurrences and kinds PASS76places/85occurrences; benchmark fmt --check and git diff --check PASS. Exception policy and move receipt unchanged.
Native: no laptop compilation/test/Clippy. Existing generate-twice/profile-byte test, explicit-root refusal and Rust architecture suite remain required through the queued mini run; Mac/Linux runtime not claimed locally.
Selection: affected --list PASS14paths/3roots/15affected; external affected+coupling, no web gate. Preview only, not a native gate pass.
Integration: current main31329b49 merged at3cbaa7b2 without manual frozen/web edits; only the three scoped repair files plus this Result changed manually.
Network: reviewer confirms both live workers contain44a8ae0c and share ~/.kyubi-network-tests.lock; workerA train192724-a waited while workerB testPID69535 held inode19681120. Adoption dependency cleared; workload recurrence remains observed.
Tutorial: existing coupling-ratchets.md applies unchanged. No new operator behavior, data/WAL format, credential, dependency, admission deadline or test retry.
Handoff: refile only repaired coupling in its released audit slot after private-origin push; await exact native receipt, then continue smallest-crate reductions outside frozen files.
