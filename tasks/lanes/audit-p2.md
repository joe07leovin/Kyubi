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

### N19 held candidate refresh — current main ee794ff5
Merged current main. Kept main's essential/advanced grouping, field-specific refused-connection notices and reconnect label together with declared-list Save/Test/Reconnect refusal. Both the localized-list operator test and main's essentials regression are retained independently. No new layout, CSS token, library, operating limit or protocol/name switch. Local PASS: pinned fmt and all-target Clippy -D warnings for adapter-contract, engine-api and front-door (1m36s), web typecheck, configured lint, focused Vitest (3 files, 45/45). Existing target and locked node_modules reused. Fresh mini runtime/platform/browser evidence remains pending. Held outside the two-slot queue, not COMPLETE.
