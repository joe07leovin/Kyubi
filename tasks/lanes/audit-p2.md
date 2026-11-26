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

### N15 queued submission — 2026-11-26
Merged current main 8e93fe7b; sole conflict was the N14/N15 Result append, resolved by keeping both histories. No gate selection, policy ownership or test assertion changed in this merge. Local PASS: changed Python syntax/TOML; normal no-build selection preview (0 Rust crates, affected/package checks, no web); pinned architecture-crate fmt/all-target Clippy -D warnings (59.80s). Fresh Python/runtime/architecture proof is queued on the mini; prior held status above is historical, not a green result.
