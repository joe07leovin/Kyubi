# 025 — A test that fails once is a fault
Status: BUILT

Do this before the REDO of 024.

## Brief
Goal: WANT "Never break" (no silent loss, nothing acknowledged before it is sealed). On
2026-11-14 a smoke failure first taken for a slow laptop was a real race in how a source
restarts. Three more timing failures are open. Owner: "we need to take care of race conditions
instead of ignoring". Find each cause and fix it where it is.
Change:
1. One repeat-under-load runner in tools/, reusing the smoke runner and cargo, nothing new
   beside them: it runs a named test or smoke case N times while a load of its own keeps the
   processor and the disk busy, keeps the evidence of every failing run, and prints runs,
   failures and the first failing output. Counts, load and time limits are data.
2. Reproduce, find the cause of, and fix each of these:
   a. `kyubi-source-process` tests/session.rs: the three `capability_*` cases fail with
      `Configuration(Protocol)` and `shared_qualification_requires_a_real_process_outage_and_
      sealed_recovery` with "Discovery did not close cleanly" when the machine is busy
      (30 of 30 pass alone).
      The same symptom in `kyubi-bin` (seen 2026-11-14, twice, under load; 14 of 14 pass
      alone three times): `workspace::ui::package_setup_tests::package_settings_pending_
      draft_is_preserved_...` and `workspace::ui::package_tests::package_workspace_browse_
      uses_entry_host_...` fail with "source process protocol mismatch; session closed".
      A slow start of the fixture source is being read as a wrong protocol.
   b. "plugin process timed out": native-http-json tests/profiles.rs
      `every_sap_part_reads_its_records_exactly_through_next_links`, and once the smoke case
      `native-rest-business/short`.
   c. Whatever else the runner shows when the shared source suite, the shared sink suite and
      the template smoke cases run fifty times under load.
3. Fix at the cause. A retry or a longer time limit is not a fix. If the cause is a budget
   that is honestly too small, it is data, it changes in data, and Result says why that
   number is right.
4. Each race fixed gets a test that forces the bad ordering where that is possible, and in
   every case passes the runner's count under load.
5. A failure the product could show a person (a child that does not close, a plugin that
   does not answer) ends in a plain cause in `status`, never a hang.
Don't: the Docker real-server cases (they are on the lanes); disable, ignore or loosen a
test; new features; any change to what a passing run seals.
Check:
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on touched crates;
  `cargo test` for touched crates; the adapter-agnostic guard.
- Result holds one table: each case, runs and failures under load before the fix, the cause
  in one sentence, runs and failures after.
- Tutorial: nothing for a plant user to try; say so, and put the runner's one command in
  docs/adapter-starter-kit.md.

## Result
Commit: task 025 (this commit).
| Case | Before: runs/failures | Confirmed cause / change | After: runs/failures |
|---|---|---|---|
| Discovery / setup Protocol errors | AP source 1/1 (3 cases); clean LF + actual push-source combination control 1/1 (the exact 2 reported bin cases, no added load) | Tagged replies buffer float hints as Number maps with arbitrary_precision; deserialize through Number, retaining f64 API/wire/validation. Existing serde_json moved from dev to runtime dependency. | Main CRLF + AP source 50/0 (ipj92_1j), setup 50/0 (ql9mx45m); fixed LF + actual bin/push-source invocation 50/0 (r3xdgd8_/kyubi-smoke-n8r5_y86). Pre-fix CRLF without push-source: 14 tests PASS; independent CRLF cause unconfirmed. |
| Shutdown/drain ordering | 50/4 (bsn0y38e) | Fixture's 20 ms timer could precede the first admitted read; handshake now forces read/shutdown/reply order, preserving all 3 event assertions | 50/0 (so7k33k2) |
| Source fixture startup / qualification | 8/3 (7und4l26), then 8/4 (8siiouj6) | Fixture-only 3 s exchange / 20 s whole-case caps were below the existing declared 10 s / 90 s budgets; now reuse those data authorities. Forced 3.5 s startup regression; live latency stays 3 s and cancellation/drain assertions unchanged. Defer unused HTTP/runpy initialization. | Default and AP suites PASS; full AP suite 50/0 (ipj92_1j) |
| Business profile / REST smoke | SAP 50/0; contract 1/1 with 2 timed-out parents (l_rlc7o4); REST smoke 2/2 (oy4yqoo2) | Parallel fixtures repeatedly installed private executable copies; share immutable artifact ownership with bounded Weak lifetime, keeping mutable state private. Shipping plugin/RPC limits unchanged. | Full native suite PASS; contract/profile suites 5/0 (pwrra32s), REST both path shapes 5/0 (exl8arh6), SAP 50/0 (w5kngzbb) |
| Shared sink suite | 50/0 (1p4tdgth) | No sink change needed | Same 50/0 |
| Template source smoke | 50/1 (8btdv7vu) | Whole readiness inherited 10 s while one RPC permits 10 s; disposable workspace imports the existing harness's 90 s lifecycle budget through reviewed settings; shipping defaults unchanged | 50/0 (e18tsfs3), short and deep paths |
| Queue smoke / execution pause | Earlier source and queue batches each 50/1, run 45 paused about 13,300 s against a 600 s cap (e60ggc9o, eszwd_7b) | Retain failures; temporary Windows awake request through owned cleanup, restore caller state on exit; no power-plan/display setting change | Queue 50/0 (y_edekrw), short/deep, independent replay/loss/order assertions retained |
Runner: tools/repeat-load.py / .toml; named Cargo/smoke cases, bounded owned CPU/disk load, progress and every failed output retained; dead load workers invalidate a batch. No retries added.
Gates: fmt PASS; affected core/source/bin/native all-target Clippy -D warnings PASS; core suite including adapter guard, default/AP source suites, package setup and native suites PASS; 24 Python regressions PASS.
Evidence: all names above have kyubi-smoke- prefix in TEMP; baseline failures/policies copied to kyubi-smoke-c8r3c034/index.json; LF checkout provenance/controls in kyubi-smoke-r3xdgd8_. User edits, demo state, credentials and user WALs untouched.
Tutorial: nothing for a plant user to try; runner command in docs/adapter-starter-kit.md. Docker and native non-Windows gates excluded from this pass.

## Review
