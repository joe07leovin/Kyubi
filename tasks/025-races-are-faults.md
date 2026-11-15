# 025 — A test that fails once is a fault
Status: DONE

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

Commit: task 025 (this commit); Windows checks PASS: fmt, affected all-target Clippy -D warnings, workspace 1856/0 (6 explicitly ignored), 45 Python tests (Docker cleanup excluded), final settings recheck; full local smoke 38/0, 76 forms.

| Case | Before runs/failures | Confirmed cause / change | After runs/failures |
|---|---|---|---|
| Discovery / setup / configuration combinations | AP source 1/1; exact LF bin+push 1/1; config+gateway+push 1/1 (3 tests) | Global arbitrary_precision changes buffered numbers and TOML serialization. Removed the feature; exact JSON numbers and the prior payload spelling stay adapter-owned; shared slice selection reused. | Source capabilities 50/0; configuration combination 50/0; historical LF+push 50/0 retained. |
| Shutdown/drain ordering | 50/4 | Fixture timer preceded the first admitted read; handshake forces read/shutdown/reply ordering. | Historical fixed run 50/0; current workspace suite PASS. |
| Source startup / qualification | 8/3 then 8/4 | Fixture caps were below declared exchange/lifecycle budgets; unused imports deferred. Missing plugin Python now fails plainly rather than skipping. | Historical AP suite 50/0; current source suite PASS; missing-prerequisite negative check PASS. |
| Business profile / REST smoke | SAP 50/0; contract 1/1 with 2 timed-out parents; REST 2/2 | Parallel fixtures copied executables repeatedly; immutable artifact ownership shared with bounded Weak lifetime, mutable sessions private. | Historical profile/contract 5/0, REST 5/0, SAP 50/0 retained; current workspace PASS. |
| Whole readiness / template | 50/1 | Several exchanges/startup shared one 10 s cap. Shipped whole lifecycle now uses the existing 90 s discovery budget; exchange stays 10 s. Load/review rejects whole below exchange; repair access remains available; timeout cause survives rollback status and sealed audit. Smoke-only override removed. | Historical template 50/0; current budget/repair/timeout-status regressions PASS; full local smoke PASS. |
| Queue / execution pause / sink | Queue and source batches each 50/1; sink 50/0 | Temporary Windows awake request covers owned cleanup, then restores caller state; no power-plan change. | Historical queue 50/0 and sink 50/0; current workspace PASS. |
| Busy live WAL read | DNP3 2/2, each read exceeded 120 s | CLI chased refreshed heads and rescanned prefixes; reuse one verified snapshot visitor. Smoke polls incrementally. Regression forces append and ACKED publication during the read. | Snapshot 50/0; DNP3 short/deep PASS; 41,117 ordered records in 12.15 s while collecting under load, 120 s unchanged; zero missing/repeated/reordered. |
Evidence: readable before index C:/Users/User/Documents/ChatGPT/025-evidence/before/index.json; after index C:/Users/User/Documents/ChatGPT/025-evidence/after/index.json (includes full smoke index). Run cleanup before allocation/after each case uses 24 h retention and existing 32 GiB cap; active/foreign/linked evidence preserved.
Tutorial: nothing for a plant user to try (fault/harness repair); unchanged developer command in docs/adapter-starter-kit.md now finds compatible Python from the old launcher.
Limits: Windows disposable fixtures only; Docker/external credentialed servers and non-Windows excluded. Independent CRLF cause unconfirmed; per-reading receipt bloat remains a separate task.

## Review
Verdict: DONE (2026-11-15). All seven fixes are in and seen by me.
Ran on the laptop in a second, clean checkout: fmt; workspace clippy -D warnings, all
targets and features; `cargo test --workspace` 1,856 pass, 0 fail, 6 ignored (the three
built-together tests included); 45 Python tests; the full smoke set without Docker 70 pass,
2 fail, 28 skip; native-dnp3 short and deep pass in 72 s (was over 5 minutes, or a timeout);
the documented runner command with this laptop's default Python 3.8. Evidence and the
before/after indexes are readable. Logs: C:/Users/User/Documents/ChatGPT/review-logs/025-redo.
Done means: 1 yes; 2 yes (unit, smoke, 50-run load batches, hostile values, no loss or
repeat in a live read); 3 developer command only, followed; 4 yes; 5 yes; 6 below; 7 yes.
Does not cover: real servers in Docker; non-Windows; one receipt record per reading still
doubles a consuming source's log (known hole 33).
Found by this review, not caused by this task: native-bacnet smoke fails when Windows has
reserved the UDP port the harness picked with a TCP probe (WinError 10013; known hole 36).
Small: the evidence folder setting is named after this task (../025-evidence); rename it.
The seven fixes asked for in the first review are in the history of this file.
