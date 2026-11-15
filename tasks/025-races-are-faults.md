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
Verdict: REDO (small). The four causes are real and fixed; five loose ends remain.
Ran on the laptop 2026-11-15: fmt, clippy -D warnings (core, source-process, native-http-json),
their tests with the plugin Python set (about 300, guard included), 37 Python tests, the two
reported kyubi-bin cases built together with push-source (14/14), and source-capabilities
50/0 under load through the runner. Not run by me: the template and queue smoke batches, the
business batches, the full kyubi-bin suite. Logs: C:/Users/User/Documents/ChatGPT/025-evidence/review.
Done means: 1 partly (above); 2 no (fixes 1, 2); 3 no (fix 4); 4 yes; 5 no (fix 3); 6 below; 7 n/a.
Does not cover: Docker real-server cases, non-Windows, races outside source, sink and smoke
fixtures. My Brief was wrong on case a: it was a decode fault from built-together features,
not timing, and I had kept no log; the logs are now in 025-evidence.
Fixes:
1. Readiness budget. Shipped `runtime.handover_timeout_ms` is 10 s and covers several
   exchanges that may each take 10 s; the smoke workspace now sets 90 s, so smoke no longer
   runs the shipped number. Decide it in the shipped data (Brief step 3): either 10 s is
   right and smoke uses it, or it changes in config/runtime-defaults.toml with the reason in
   Result. Add a load-time check that the whole-readiness budget is not below one exchange
   budget, and a test that a readiness timeout shows its plain cause.
2. Evidence the reviewer can read. Every kyubi-smoke-* folder named in Result is "access
   denied" outside your sandbox. The runner writes evidence where the reviewer can open it
   (a setting), and Result names the before and after index files there.
3. Evidence does not grow without a limit: 133 kyubi-smoke-* folders are in TEMP now. Reuse
   the existing size limit in tools/smoke/settings.toml; say what is trimmed and when.
4. The command in docs/adapter-starter-kit.md fails as written on this laptop (`python` is
   3.8; tomllib is missing). build_setup.py and the runner find a Python that is new enough
   (the plugin Python setting, or `py -3`) or say plainly which to use; then the documented
   line runs unchanged.
5. `fixture_startup_uses_the_declared_exchange_budget...` returns early and passes when the
   plugin Python is not set. A missing need is a failure with a plain cause, not a pass.
6. Added 2026-11-15 05:10, the most important one: this commit breaks the DNP3 smoke case.
   `native-dnp3` short and deep PASS on 573044d and FAIL on 9dfbf2b (and on main), every
   time, also with the 573044d tools/smoke on the newer binaries, so it is the program, not
   the harness. Symptom: `kyubi read --since 1 --json` exceeds its 120 s limit while the
   collector runs; the same read on the kept state with no collector takes 6 s for 58,126
   records; the log grows by about 390 records a second with `interval_ms = 100`.
   Reproduce: build, then `tools/smoke/run.py --no-build --case native-dnp3` (no Docker).
   Evidence: C:/Users/User/Documents/ChatGPT/025-evidence/dnp3-regression. Find the cause,
   fix it there, and run the full no-Docker smoke set before BUILT, not only the cases named
   in the Brief. My review missed it for the same reason: I ran one batch, not the full set.
   Second sample at 06:45: 573044d passes again (2 of 2 builds, 4 forms); 9dfbf2b and later
   fail 4 of 4 builds. The commit changed only two product files (the range decoder and the
   serde_json dependency of kyubi-core), so the mechanism is not known: do not assume it.
   What the kept log shows (read-all.json in the evidence folder): the simulator sends the
   next event as soon as the last is confirmed, about 150 readings a second on one channel;
   every reading is followed by one "sealed through" record, so the log holds 29,049
   readings and 29,049 receipts; the smoke check re-reads the whole log on every poll.
   CORRECTION 07:45, read this first: I was wrong to say this commit breaks the case. A third
   run of 573044d FAILED both forms while I sampled `kyubi status --json` every 14 s
   (baseline-573044d-FAIL-when-status-polled.log). The same binary sealed about 150 readings
   a second, like the newer ones. So the case was already on the edge and loses a little
   more often after this commit. The fault to find is not in this commit: a `read --since 1
   --json` of about 40,000 records takes over 120 s while the collector is sealing 300
   records a second, and 6 s for 58,000 records when nothing is writing. Find why a live
   read is that slow (it is a product fault, a person reading the log of a busy site hits
   it), fix it there, and give the smoke check a way to read only what is new. Do not raise
   the 120 s limit.
7. Added 2026-11-15 10:05: the fault you fixed for discovery ranges has more places. On main
   (69ee4b3), three tests pass alone and fail as soon as kyubi-push-source is in the same
   build (so also under `cargo test --workspace`):
   `cargo test -p kyubi-config -p kyubi-gateway -p kyubi-push-source --test setup --test
   configuration_input` gives kyubi-config tests/setup.rs `candidates_survive_checkout_line_
   endings_without_accepting_metadata_changes` ("descriptor schema is invalid") and two in
   kyubi-gateway tests/configuration_input.rs ("invalid configuration syntax or schema at
   line 14, column 1"); without `-p kyubi-push-source` all 13 pass. Logs:
   C:/Users/User/Documents/ChatGPT/025-evidence/built-together. Fix the class, not three
   places: find every type that decodes a number through a buffered path (tagged, untagged,
   flattened) and make it independent of which features share the build, or stop the
   feature leaking (one place that owns exact-number parsing). Add the built-together
   combination to the checks so `cargo test --workspace` is the gate.
