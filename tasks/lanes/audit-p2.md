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

## Result — N16 (candidate; mini gate queued)
Cause: `kyubi-role-screen/src/lib.rs:Prepared::start` created Ports/workers only when Door.prepare accepted enabled HTTP settings; dropping/restarting that owner recreated backend computation.
Changed: the role composition registers backend and HTTP as separate services; one bounded process-local ownership slot, no static. Backend starts independently of front-door.toml; HTTP attaches to the existing read/command capabilities and never starts workers.
Safety: duplicate backend/cross-site attach refuses; failure to bind HTTP leaves the backend owner intact. Existing engines, stores, settings, record/approval paths reused; no dependency changes or engine-to-engine edges.
Tests added: normal-role preparation with HTTP disabled (old path yields zero backend services); actual HTTP off/on/restart including a phase with no HTTP, identical independently read canonical document WAL records and learned ranges; occupied bind, duplicate ownership, hostile upload and exact writer-close event.
Gate: queued on the mini via coord; no builds/tests on the laptop. Rustfmt editor formatting and git diff --check only; compilation, regression/affected runs and separate old-code execution are not yet claimed passed.
Tutorial: `docs/tutorials/headless-site-views.md`, one disposable walk against real HTTP binding and local sealed logs.
Load/security: three document phases and 24 sealed readings per mode, no browser requests driving progress; one owned backend; hostile input changes no document set. Existing broader role suites remain part of the affected gate.
Limits: service lifetime is independent; Cargo/install capability is still the existing screen role. This does not create a new headless feature/profile, split crate packaging, certify high throughput or prove other platforms before mini results.

## Repair — N16 main integration (2026-11-26)
Cause: both N16 and main appended tests at the same end of front_door_tests.rs; mini could not merge them.
Changed: retain both the backend_lifecycle module and main's ended helper plus program-file/cross-site tests. Main's independent changes to lib.rs are preserved. All-target Clippy then exposed the old occupied-port fixture lacking its backend owner: start it through Service, assert it survives HTTP bind failure, and shut it down explicitly; no test removed or weakened.
Integration: origin/main dd0b8be7 merged; scoped fmt/Clippy result filed in inbox/audit.md. Lifecycle runtime, byte-identical document WAL/learned ranges, refusal/cancellation and main's added tests remain mini-only. Held outside the two-slot queue, not mini green.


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

### N16 held candidate refresh — current main ee794ff5
Merged current main, retaining the independent backend lifecycle module plus both N10 prepared-cache identity regressions and N14 Result history. Main's N11 scan limits and tests remain intact; no production policy, deadline or assertion was relaxed. Local PASS: pinned fmt and all-target Clippy -D warnings for kyubi-role-screen only (2m53s; native environment setup occurred before compilation), existing target, two jobs, incremental off. Runtime off/on/restart WAL/learned-range equivalence remains a fresh mini proof item. Held outside the two-slot queue, not COMPLETE or runtime green.
