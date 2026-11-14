# 025 — A test that fails once is a fault
Status: BRIEF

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

## Review
