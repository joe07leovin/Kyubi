# Lane: store-changes - store only what changes, and compress (edit on the laptop, build on the Mac mini)
Status: BUILT

Owner 2026-11-25.
Measured on the plant run (Mac mini, 6 h): 670,558 readings delivered, only 3,329 distinct (point, value); the
plant's broker resends unchanged values ~39/s and every one is sealed (~400 B per reading, log 264 MB, Postgres 1 GB).
That is ~5.6 GB/day for a small plant. Fix whole, branch main-work/store-changes:
1. Report by exception at sealing: a reading is sealed only when it differs from the point's last sealed value beyond
   its deadband (absolute and/or percent, per point, unit-aware; settings with a pack default; 0 = every change), or
   its quality or status changed, or the heartbeat interval passed (a setting) so silence never looks like a dead
   sensor. Folded repeats are counted: the next sealed record carries "unchanged Ãƒâ€”N since t", so the tamper-evident log
   still accounts for every message received. Never folds across a gap, a restart or a quality change.
2. Compression: sealed segments compressed (zstd, level a setting) BEFORE at-rest encryption; reads and verify are
   unchanged for callers; old uncompressed segments still read. Measure the size per reading before and after.
3. Outputs follow: history rows only for sealed changes; current tables as today.
4. Tests: a deadband and heartbeat property test; restart and gap never fold; verify still proves the count; a 1M
   repeat soak (sizes before/after in the proof); old logs read. All three platforms.


## Rules (rules.md applies in full)
- Edit only in C:\Users\User\Documents\ChatGPT\kyubi-audit. Builds and
  tests run on the Mac mini: `powershell -ExecutionPolicy Bypass -File mini-check.ps1`. Never build on the laptop.
- The log's guarantees are not weakened: ADR 0003 (WAL format) gets an "as built" note for compression and folding.
- No tool or vendor names in branches or commits.

## Proof (paste to the architect)
What changed, the tests (each fails on the old code), sizes per reading before and after on the 1M soak, and the mini
check passed with its crate count. Push: `git push origin main-work/store-changes`.

## Result
Commit: Rust code verified at `281c7756`; final commit adds this Result, the owner's disk rule, tutorial wording and normal-CLI CI steps only.
Changed: owned reporting defaults and per-point absolute/percent bands, selected unit conversions, heartbeat and quality/status boundaries; captured policy evidence; independent Zstandard blocks inside unchanged segments before encryption.
Durability: every folded input counted before source acknowledgement; sender IDs and exact last observation retained; failed appends do not commit comparison state; conservative capacity fallback keeps full inputs.
Outputs: SQL profiles declare history statements and refuse unclassified receipts before writes; current tables, publishing, rules and independent command readback use exact newly received observations and original sealed references.
Recovery: the cold durable scan, recent cache and time lookup recognize the receipt's exact last observation; they never invent source-time/value keys for discarded intermediate inputs.
Old behavior: disabling folding, compression or current projection fails targeted assertions; actual previous raw-only recovery code fails the reopened plain/compressed-log regression. Not every test was separately run on an old binary.
Tests: deadband/heartbeat property, gaps/restarts/quality, IDs/exact large integers, malformed policy/codecs, original admission/byte budgets, seek/rotation/old logs, actual encryption, failed disk write/retry and current/readback/recovery consumers.
Gate: `== fmt: ok`; `== clippy: ok`; `== architecture: ok`; `== tests: ok`; no architecture rule weakened or new engine dependency introduced.
`AFFECTED RUN PASSED: base origin/main, 123 crates, head 281c7756` â€” `powershell -ExecutionPolicy Bypass -File mini-check.ps1`, Mac mini, one existing lane checkout and target.
Soak: 1,000,000 sent and verified; regular WAL file sizes before 180,000,356 bytes (180.000 B/input), after 316,952 bytes (0.317 B/input); a batched single-point repeat fixture, not a plant forecast.
Tutorial: `docs/tutorials/store-changes.md`; normal CLI install/configure/collect/read/verify passed with 3 full readings and 10 count receipts; context-boundary assertions and their negative cases passed.
Load/security: state/batch/decode budgets bound growth; full input retained at capacity; malformed/oversized input refuses, disk failure never acknowledges; new compression dependencies have permissive BSD licences and no matching unpatched advisory in the checked RustSec entries.
Platforms: macOS 123-crate gate PASS; Windows 1.99.1 cargo check --locked --all-targets on 16 packages PASS at e746c1e1. Linux Debian 13.7 x86_64 at the same SHA compiled; contract 3, MQTT 1, rules 2, screen reads 1, SQL 1 and Python 2 passed. Linux disk tests/soak/CLI remain unverified: overlay refused, no CAP_SYS_ADMIN or loop device; ext4 follow-up could not mount. Owner accepted ready for review with this limit explicit. Cloud task 6b075205-d6dc-83eb-a0a4-b359243a006b. Actions quota exhausted; no further investigation.
Limits: in-band intermediate values/times are deliberately sampled; later history can add their full details. Low batch occupancy and sender IDs limit savings. No six-hour plant, 20,000-point throughput or power-loss qualification claimed.

## Current-main conflict repair — 2026-11-27
Cause: exact bea35cde mini receipt refused a real merge conflict; integrated main efbae441 once, per updated coord rules, without chasing later main movement.
Resolution: retain compression plus retention policy, observation plus output-mapping lockfile edges, SQL history classification plus arrived-readback declarations, both numeric-format entries and all MQTT/current-value/backend tests. All ten conflicted files retained both sides; conflicted TOML parses. Cargo normalized two blank lockfile lines, no dependency version changed.
One compiler repair: main's new SQL mapped-row fixture lacked folded; its synthetic normal reading now sets folded:false, matching the other fixtures. No production behavior, assertion, limit, golden, dependency rule or filesystem safeguard was relaxed.
Local pinned Windows proof: all17 changed crates fmt --check PASS; all-target Clippy -D warnings PASS after that diagnosed fixture error (resume35.35s). One no-fail-fast own-target run PASS:112 target summaries,1290 passed,0 failed,39 existing ignored; architecture included once. No full-workspace, bench, example or manually enabled ignored gate. Exact logs target/storage-merge-light.log, storage-merge-light-resume.log, storage-merge-runtime.log and storage-merge-test-summary.json.
Fresh disk soak: sent=verified=1000000; regular files180000356B before and316952B after (180.000 versus0.317B/input), matching the earlier controlled repeat result. Normal CLI, old-log/compression, current view/readback, delivery, ownership, crash/restart and retained-backend regressions passed. Live Docker cases were disabled as configured; no UI acceptance claim.
Cost/limits: runtime invocation4332.4s includes18m38s initial compilation plus existing nested-driver builds, serial TLS load and integration workloads; this is a costly cold Windows proof, not a production-throughput or build-budget qualification. Minimum free7.288GiB above unchanged5GiB floor; same target, two jobs, incremental off, no cleanup or user data changes. Passed targets were not repeated.
Fresh affected/macOS proof queued at the new merge head; old123-crate Mac proof is historical, not relabelled. Linux disk runtime remains unverified: it needs ordinary local ext4/XFS or a privileged disposable block filesystem; the prior cloud provided only overlay without mount/loop privileges. Owner previously accepted this explicit review limit.

## Selector repair — 2026-11-27
Cause: mini f9d1d94d exited2 before tests because this branch's storage workflow and smoke-reporting test had no reviewed input ownership.
Fix: register the workflow's11 actual Rust owners, web build and executable build/accounting/checkout/reporting checks; register the reporting fixture's own Python check without selecting Rust. Unknown files still refuse; no blanket workflow or tools exemption.
Regression: both new ownership tests fail on the missing registrations (2 errors, target/storage-selector-before.log); after the data fix, full selector plus receipt-reporting suites PASS27/27 in29.431s (target/storage-selector-after.log).
Actual branch preview now accepts all91 changed inputs, selects affected/build-tools/check-accounting/checkout-bytes/smoke/smoke-reporting and web. It expands the existing branch's workspace contract/manifest changes to130 crates; that heavy gate belongs on the mini, not this laptop.
No Rust, limits, assertions, formats or production behavior changed in this repair; the already-passed1290 runtime tests were not repeated. Prior platform and Linux disk-runtime limitations above still apply. Fresh mini result remains pending at the repaired head.

## Incompressible near-limit review repair — 2026-11-27
Cause: Compressor::record constructed/validated a Compressed record before rejecting a non-saving stream; valid near-limit raw input could expand past the wrapper bound and fail append.
Fix: return the existing raw fallback when compressed bytes are at least the original length, before wrapper construction. Keep the final full encoded-size comparison, kind admission, logical byte budgets, encryption path and immutable format bounds unchanged; no dependency or setting added.
Old-code proof: the new deterministic entropy fixture fills exactly MAX_FRAME_PAYLOAD as an envelope; its packed stream exceeds that bound. Uncompressed append/close/reopen/verify succeeds, then old compression-on append fails (0/1, target/store-fallback-before.log). No limit or assertion was widened.
After: the same test passes both modes, requires original stored bytes, exact logical/readback envelopes and chain verification. Pinned fmt/Clippy PASS; all WAL own targets PASS168,0 failed,1 pre-existing ignored; architecture PASS59/59. One scoped gate199.1s, minimum7.723GiB, target/store-fallback-gate.log. No local130-crate or explicit ignored run.
Tutorial: docs/tutorials/store-changes.md states that non-saving compression preserves accepted raw capacity. Disposable fixtures only; production evidence/keys/data untouched.
Mini: new head queued for the existing Storage branch; b2dae012’s130-crate train is historical, not proof of this patch. Missing Linux disk-runtime qualification remains explicit as previously accepted by the owner. Next N06 after handoff, unless a fresh red result arrives.
