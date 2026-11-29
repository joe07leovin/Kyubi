# Checks that cannot pass by doing nothing, and a scan of what we depend on
Status: BUILT — dependency gate remains red; unresolved findings in Result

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

### Part 2 — dependency and secret policy
Added `deny.toml` (all targets/features, deny advisories and non-allowlisted licences,
report duplicate versions, crates.io only) and `.gitleaks.toml` extending the MIT
scanner's standard rules. `python tools/checks.py security` runs both checks even
when dependency policy fails, scans all local refs/history and tracked/unignored
working files, refuses shallow history and checks every exception's reason/dates.
Scanner versions and Linux archive SHA-256 pins are data beside the workflows.
Linux checks out full history, verifies/installs those binaries, runs the command
and the disposable hostile-branch probes. No history was rewritten.

Dependency scan findings and disposition (RustSec database
`4ef2df8e806a65e2f1ecc14f56f51249062b23d6`):
- Fixed calamine 0.37 -> 0.38 (RUSTSEC-2026-0436); moved the remaining quick-xml
  0.38 user to the existing workspace 0.42 (RUSTSEC-2026-0194/0195). The parser
  migration retains raw attribute/text unescaping rather than adding normalization.
- Fixed tiberius 0.12 -> 0.13: removes rustls 0.21, webpki 0.101, pemfile 1 and
  tokio-rustls 0.24, including RUSTSEC-2026-0346/0349 and the old webpki findings.
- STILL FAILING, not waived: RSA 0.9.10 RUSTSEC-2023-0071. Its fixed 0.10 uses
  a different signature/randomness generation than the existing certificate builder;
  no compatible lock-only upgrade exists. Certificate-generation migration remains.
- STILL FAILING, not waived: webpki 0.102.8 through the latest rumqttc 0.25.1:
  RUSTSEC-2026-0049, 0098, 0099, 0104, 0382. Upstream pins that incompatible
  generation; replacing/patching the client needs transport qualification.
- STILL FAILING maintenance advisories, not waived: paste (2024-0436) through
  ratatui/tui-textarea; rustls-pemfile 2 (2025-0134) through current TLS consumers;
  unsafe-libyaml (2024-0449) through async-opcua's serde_yaml. Replacing their
  owning libraries is not a compatible dependency update.
- STILL FAILING licences, not waived: MPL-2.0 on async-opcua, -client, -core,
  -crypto, -macros, -nodes and -types. No permissive replacement was introduced;
  replacing that SDK is a separate adapter implementation, and its licence cannot
  be changed here. GPL/LGPL/AGPL and MPL remain outside the allowlist.
- The initial 54 unpublished first-party licence diagnostics are scoped out by
  the existing publish=false ownership boundary, with a named dated policy entry;
  no first-party licence was invented and registry dependencies are still checked.
  Path-only workspace dependencies are exempt from wildcard version diagnostics;
  external wildcard requirements remain denied. Sources pass.
- Duplicate-version warnings are reported, as requested, for base64, block-buffer,
  const-oid, cpufeatures, crossterm, crypto-common, digest, fallible-iterator,
  foldhash, getrandom, hashbrown, heck, hmac, itertools, linux-raw-sys, lru,
  num-bigint, r-efi, rand, rand_chacha, rand_core, rustix, rustls-webpki, sha2,
  socket2, syn, unicode-width, wasi and windows-sys. No unqualified major-version
  migrations were made just to suppress these warnings.

Secrets: four history matches: Tulip's literal demo-key/demo-secret in two commits,
eMaint's literal simulated-session-token, and the public disposable TLS fixture
private key. Three working-tree matches are the same test values. Each history
exception pins the exact commit/path/rule/line fingerprint; each working exception
pins path/rule plus whole-file SHA-256. Names, causes and added/expiry dates are
recorded in `.github/checks.toml`; all expire 2027-02-15. No real secret was found,
no broad scanner allowlist added, no history rewritten. Both secret scans PASS with
zero unexcepted findings. New/changed values fail; old exceptions expire closed.

Actual hostile runs: `python tools/tests/security_probe.py` PASS: known RSA advisory
caught with nonzero status; GPL-3.0-only dependency caught with nonzero status;
a token and private key committed on a disposable hostile branch, then removed
from HEAD, still caught in history with nonzero status. Date regression advances
past expiry and fails. These probes use temporary repositories, not this history.

Validation: scoped all-target Clippy on the three upgrade consumers PASS; workbook
suite PASS (36 tests), XML unit tests PASS (3), native wire/sequence-hole probes
PASS (2). Native installed source contract FAILS on overlay; SQL destination suite
has 5 pass, 1 FAIL on overlay. No product storage policy was bypassed. Python tool
regressions PASS (31 tests, 2 explicit ignores: Windows semantics and Docker cleanup).
The Docker daemon is available: the named Docker run was attempted and its six
browse tests FAIL because the pinned image download is Forbidden; later Docker
binaries were not executed after that failure. This corrects the provisional
"Docker unavailable" wording in part 1. Windows and real SQL-server/TLS integration
were not run. Full source/destination storage qualification needs supported storage.
The security command intentionally exits nonzero for the remaining nine advisory
IDs and seven MPL dependencies above: this is not a green security qualification.

### Part 3 — checkout bytes and final checks
Added the repository-wide LF rule for text, explicit binary preservation and four
named CRLF exceptions: context-010/baseline.toml, company-schema.toml, mapping.csv,
and context-011/capture.json. These frozen pre-migration answers retain -text and
their original bytes. Ran `git add --renormalize .` once: no tracked payload needed
changing (all other text was already LF); no golden output was rewritten.
A real Git clone regression proves identical source/fixture/snapshot/binary bytes
with core.autocrlf=true and false, including all four CRLF answers. Both OS workflows
run that check. The shared command now also delegates Python execution to unittest,
reports every ignore reason, and checks exact Python test names/statuses from data;
Linux and Windows tool steps use it. Added the pinned MIT DuckDB test oracle setup
in Linux CI because independent Parquet verification now requires that runtime.

Final checks: `tests tools-local` PASS — 30 run, 2 ignored with reasons, 0 failed;
line-ending clone regression PASS; scoped all-target Clippy over all ten touched
crates PASS; `python tools/build_setup.py -- cargo fmt --check` PASS; diff check PASS.
On a separate clean checkout of part 2, `tests simulator` PASS (4 run), security
executes both scanners and FAILS only dependency policy as documented (history 4
named test matches, working files 3, zero unexcepted); checkout stays clean.
No broad or ignored/full-workspace test run was substituted for these checks.
The specifically requested Docker suite was the explicit ignored-test run above.
Unrun/blocked checks and the unresolved security findings remain exactly those in
parts 1–2; Windows itself and actual elapsed-month execution were not performed.
All three parts are delivered on main-work/honest-checks; main was not pushed.

### Final accounting correction
The final clean-checkout missing-runtime run exposed a summary-label bug: failed
executions were counted as failures but omitted from "tests run". The gate already
failed closed. The common summary now includes both passed and failed executions,
with a regression for four failed executions and two ignored tests. Successful
run totals are unchanged. Delivered a small follow-up correction commit instead
of rewriting any pushed part commit; this is one extra commit beyond the three
part commits requested. The complete missing-runtime simulator now reports four
run, four failed, zero ignored. Tool checks still report 30 run, two ignored.
