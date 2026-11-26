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


## N18 Result — candidate, queued gate pending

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
