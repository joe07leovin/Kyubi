# Checks that cannot pass by doing nothing, and a scan of what we depend on
Status: BRIEF

Branch: main-work/honest-checks, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/honest-checks.md and build it.`

## Brief
Goal: a green run means the tests ran, and what Kyubi is built from has no known hole, no
forbidden licence and no secret in the repository (WANT "Never break"; owner 2026-11-14:
security is part of every task).
Covers: the test harnesses, tools/, the CI workflows, one policy file. Does not cover:
product behaviour, any fix inside a package beyond what a finding needs.
Build on: tools/build_setup.py, tools/smoke/run.py (exit code 2 for SKIP already exists),
`cargo_exact` (requires the exact test name in the listing), the three workflows.

Change, part 1, no silent skip:
1. Find every test that returns early and passes when a setting, tool or file is missing
   (start: KYUBI_TEST_PLUGIN_PYTHON in crates/kyubi-source-process/tests/session.rs:37, then
   grep for the same shape in every crate and in tools/). Each becomes one of: a failure with
   a plain cause when its need is absent, or `#[ignore]` with the reason, run by a named
   command. No third kind.
2. One command prints, for a run: tests run, tests ignored with reason, and fails if a test
   expected by a list (data, beside the workflows) did not run.
Change, part 2, what we depend on:
3. One policy file (cargo-deny or the equivalent already permissive-licensed): known
   advisories, licences (MIT, Apache-2.0, BSD and the like only; no GPL/LGPL/AGPL), duplicate
   major versions reported, sources limited to crates.io. Every exception is listed with a
   reason and a date.
4. A secrets scan over the repository and its history with a rule file; every finding is
   removed or listed as a named test value with a reason.
5. Both run from one tools/ command and from the Linux workflow. Fix what they find: update
   or replace a dependency; where that is not possible say why in Result.
Change, part 3, same files everywhere:
6. A `.gitattributes` that makes every checkout byte-identical (LF) for source, fixtures and
   snapshots, with the files that must stay CRLF named. Renormalise once in its own commit.

What breaks (each needs a test or a recorded run):
- a test's need is absent: the run fails or reports it ignored; it never counts as passed.
- a listed test is renamed or deleted: the count check fails.
- hostile: a dependency with a known advisory, a GPL dependency, a file with a private key or
  token pattern added in a test branch: each is caught (show the three runs).
- a month of running: exceptions carry a date and the check fails when one is past it.
Settings, not code: the expected-test list, the licence list, the exception list, scan rules.
Don't: loosen or delete a test to make a count match, add a dependency with a non-permissive
licence, rewrite git history.
Check: the new command on a clean checkout; cargo fmt --check; clippy -D warnings for any
crate touched. Say exactly what you could not run and why.

## Result
(builder: commit per part; the list of tests that used to skip; every finding of the two
scans and what was done with it; "assumed" is not accepted.)

### Part 1 — no silent skip
Missing Python now panics with the setting's name in source-process session and
credential fixtures, ingest plugin/HTTP TLS/openMAINT/receipt/outbox fixtures and
the native HTTP answer key. Their assertions and fixture interfaces are retained.
The optional independent Parquet DuckDB verification now requires its interpreter.
Docker tests in browse, opc_plc, read_only, reconnect, security and subscribe are
explicitly ignored, with the named `python tools/checks.py tests docker` command;
existing ignored history probes run in that command too. Invoking a Docker fixture
with the skip switch set now fails. Three child entrypoints (WAL crash, outbox,
proxy probe) are ignored and their parents explicitly select them with --ignored;
missing parent environment fails. Configured preview and broker dispatch are
ignored rehearsals selected by `tests rehearsals`. The profile-suite recursion
exclusion already names its parent; its unreachable green guard now asserts instead.
Other returns inspected in every crate and tools are normal control flow, cleanup,
closed network peers, or explicit unittest skips with reasons; smoke SKIP stays exit 2.

`tools/checks.py tests <suite>` builds selected test binaries, lists exact names,
checks every listed outcome, prints executed/ignored/failed counts and ignore
reasons, and rejects missing or changed required tests from `.github/checks.toml`.
Linux, Windows and nightly test jobs use it. Expectations enumerate the affected
integration targets; filters and explicit ignored suites are data. Existing soak
and source-conformance opt-ins keep their named harnesses.

Recorded Linux runs: fixtures PASS (34 run, 2 ignored parent-driven entrypoints),
simulator PASS (4 run), missing-Python probe FAIL as required (exit 101, plain cause),
accounting regressions PASS (4 tests, including renamed/deleted and expired exception).
Full source session run: 29 pass, 1 FAIL — real sealed recovery refuses filesystem
"overlay" at its disposable temp path. This failure is preserved and not waived.
Scoped all-target Clippy on all seven touched crates PASS; formatting PASS.
Could not execute Docker fixtures (Docker unavailable), Windows, configured broker/
preview rehearsals (no supplied setup), or real WAL crash/recovery/Parquet runs on
supported storage (only overlay available). Compile checking includes their targets.
Tutorial: `docs/tutorials/honest-checks.md`, simulator steps run as written.
