# Package audit fixes
Status: BUILT

Base: origin/main `9cf3ae2`. Requested findings refer to
`main-work/audit-packages` (`d4f0a4e`), `audit-findings-packages.md`.
Scope: findings 3, 6, 8, 10–15 and the MTConnect regression for finding 1.
One commit per finding; no other audit work is included.

## Results

- Finding 10: deleted the unreachable environment-gated OPC UA subscription test.
  Setup/browse tests pass (9); no live fixture was added or changed.

- Finding 12: OPC PLC skips only for `KYUBI_SKIP_DOCKER_TESTS=1`; `0` enables it,
  matching smoke and build_setup semantics.

- Finding 8: source qualification is explicitly ignored in plain cargo runs; both
  existing qualification drivers include ignored tests, and explicit execution
  without its fixture file now fails instead of passing without work.

- Finding 15: plant probe claims explicit loss only after its fault check actually
  observed loss; external endpoint/container reads no longer claim that proof.

- Finding 6: smoke returns 0 for all PASS, 1 for any FAIL, or distinct code 2
  for SKIP without failure. A regression test covers all three and FAIL priority.
  Current eMaint tutorial already expects real PASS (POST reads landed on main),
  so the obsolete SKIP example cited by the audit is no longer present.

- Finding 14: Linux CI now runs the three Python smoke/cleanup/build-setup suites.
  Workflow execution itself remains a GitHub CI check, not a local claim.

- Finding 13: CI and `make test-kat` use one comparison driver for all four
  independent scripts; the three existing business fixtures are unchanged, and
  the full canonical/WAL/command/source output is frozen in `kat-v1.txt`.

- Finding 11: replaced dead filters with current owner restart, ingress review,
  common form, publishing tuning and supervision tests. Each uses `cargo_exact`: it
  requires the exact name in libtest listing before execution, because `--exact`
  alone also returns success for zero tests. Existing broader checks are retained.

- Finding 3: unsupported IEC 104 ASDUs retain CASDU and object addresses; a
  selected address emits EncodeFailure loss without dropping the live link.
  Unselected objects remain ignored. Tests cover selected/unselected loss,
  reconnect, and sequential/nonsequential unknown object addresses.

- Finding 1 (requested regression): an independent agent fills every requested
  sample slot and puts a sequence hole on that page. The real native process must
  return one loss plus all seven readings within an eight-event reviewed budget,
  then request sequence 10 rather than sequence 2 again. This fails with Budget
  before the one-slot reservation and passes after it. Main still had the bug, so
  the minimal `pending - 1` request correction accompanies the test. MTConnect also
  needed the current HTTP read API fields/call to compile after main's POST-read
  merge: it remains GET-only, with no body or body allowance. The test reuses the
  existing plant wire client; no second protocol driver was added.

## Validation and unavailable checks

Passed on this Linux cloud host (pinned Rust 1.99.1, Python 3.11+;
`CARGO_INCREMENTAL=0`, `CARGO_BUILD_JOBS=2`, explicit fixture Python):

- `cargo fmt --all --check` and `git diff --check`.
- `cargo clippy --locked -p kyubi-iec104 --all-targets -- -D warnings`.
- `cargo clippy --locked -p kyubi-source-process -p native-mtconnect --all-targets -- -D warnings`.
- `cargo clippy --locked -p kyubi-connectors --test setup_browse --test opc_plc --test reconnect --test subscribe -- -D warnings`.
- `cargo test --locked -p kyubi-iec104 --lib`: 22 passed, including selected and
  unselected unsupported objects, object address decoding, live link and reconnect.
- MTConnect `native_wire_probe` and `full_page_with_sequence_hole_moves_position`:
  both passed. Removing only the slot reservation makes the regression fail with
  `{'kind': 'failed', 'reason': 'budget'}`; restoring it passes. A separate external
  endpoint probe passed without claiming explicit loss.
- `cargo test --locked -p kyubi-connectors --test setup_browse`: 9 passed.
- Plain `cargo test --locked -p kyubi-source-process --test conformance` reports
  one explicitly ignored driver test. Explicit `-- --ignored` without a fixture
  fails with the required-fixture message (expected negative check).
- `KYUBI_TEST_CLEANUP_DOCKER=1 python -m unittest tools/smoke/test_run.py tools/smoke/test_cleanup.py tools/test_build_setup.py`:
  26 tests, 25 passed and one Windows-only test skipped. The real pinned Mosquitto
  cleanup fixture ran and passed; the new CI step enables it explicitly.
- `python -I tools/kat/check.py` and `make test-kat PYTHON=python3`: all four
  frozen-output comparisons passed. Injecting a changed output independently for
  each script produced failure. Rust core `known_answer`, `business_known_answer`,
  and `command_known_answer` targets also passed (8 tests total).
- Extracted the Linux runner's actual `cargo_exact` shell helper and exercised it:
  a stale name fails instead of producing a zero-test PASS. Its current common
  configure-form, historical publishing-tuning, supervision-cadence and owner
  restart tests each matched exactly and passed. The ingress CLI test matched
  exactly and reached its real WAL-dependent commit (blocked below).

Could not complete; these are not counted as passes:

- The installed IEC 104 `iec104_package_passes_unchanged_shared_suite` and MTConnect
  `installed_shared_source_contract` were attempted with `--no-fail-fast`; both
  stop at `Open(UnsafeStorage { filesystem: "overlay", ... })` in shared installed
  conformance. The exact ingress CLI test likewise stops at mapping-history WAL
  publication on overlay. No storage guard was weakened or unsafe override used.
  Full smoke/qualification needs a trusted local/block filesystem on the laptop.
- With `KYUBI_SKIP_DOCKER_TESTS=0`, OPC PLC tests actually attempted Docker rather
  than skipping: 3 non-server cases passed, but the two real-server cases failed
  pulling the pinned Microsoft image (`download failed ... Forbidden`). Cargo
  stopped at that test binary, so reconnect/subscribe runtime checks did not run.
  Their affected code compiles under the scoped Clippy command above. The image
  digest and fixture behavior were not changed.
- The requested broader connector `--all-targets` Clippy attempt is blocked by
  the pre-existing unused `Source` import in `tests/read_only.rs:27`, unchanged
  from origin/main. Only the affected targets were then checked successfully;
  no unrelated cleanup was included.
- PowerShell is absent, so `tools/test-linux.ps1` itself and Windows-only
  environment-name semantics were not run. Its exact-test shell helper and all
  replacement names were exercised directly as described above; this does not
  claim a full containerized PowerShell suite pass. GitHub workflow execution
  itself still requires CI.

Tutorial: nothing new to try; these repairs correct existing behavior and proof.

## Laptop re-check 2026-11-14 11:40, `main-work/audit-fixes` db8857b: MERGED without the IEC 104 fix
Merged, after fmt, workspace clippy -D warnings, the touched crates' tests, the smoke
runner's own tests (14) and smoke cases (MTConnect, template-source, eMaint, IEC 104): the
MTConnect full-page test (finding 1; main already had the fix, the test is new), findings 6,
8, 10, 11, 12, 13, 14 and 15.
Left out: a47c1e2 (finding 3, IEC 104 loss for an undecoded selected object). With it,
`kyubi-iec104 --test conformance iec104_package_passes_unchanged_shared_suite` fails every
run: "Reference source reported a collection failure: source configuration error". Without
it the suite and the smoke case pass. Find why the shared suite's ordinary traffic now
counts as a loss on a selected point (the simulator may send a type the package does not
decode for an address that is selected, or the address is read wrongly from an unknown
type), fix it, and show that test passing. Finding 3 stays open until then.


## System audit repair series — 2026-11-23

Owner-requested scope supersedes no historical package-audit result above.
Branch: `main-work/audit-fixes`, based on `origin/main` `bc7a17b3`.
Order: N01, N02, N05, N03, N04, N13, N14, N07, N15, N11, N12, N17, N18,
then N06 after merging origin/main. N19 is owned elsewhere; N08–N10/N16 are not requested.
N02 owner decision: refuse takeover until a site verifier is configured; local counters
never establish cross-machine exclusion.

### N01 — corrupt local authority

BUILT: fallible, bounded fence admission preserves damaged evidence;
a genuinely new package state directory is provisioned durably before initialization;
a recorded initialization followed by missing authority refuses instead of resetting. Explicit
stateless/unnumbered drivers remain supported; inaccessible configured state refuses.
Pipe regressions cover corruption/truncation, read denial on Windows, interrupted temporary
publication, lower-owner restart and legitimate first initialization. No real device is used.
The initial good-driver fixture supplied a nonexistent persistent folder; it now explicitly
selects stateless operation, while a separate negative case asserts that a blocked
configured folder is refused. The first affected integration run exposed that the host gives
packages a not-yet-created state directory; durable provisioning now preserves that supported
first-start path. The existing gateway and installed-driver tests were not changed. Their read-only describe
assertions also caught eager state creation: open now only validates, while first-write
admission provisions and publishes under the existing lease, held through the attempt. No assertion, timeout or safety guard was relaxed.
Windows' argv limit prevented whole-workspace rustfmt launch. The driver now invokes the
same formatter check once per workspace package; three tests prove none is omitted, failures
are retained and an empty selection cannot pass. Clippy/test dependency selection is unchanged.
The audit branch's push workflow runs the exact commit delta on Windows, Linux and macOS;
remote results remain pending until actually observed, not claimed from native Windows proof.

Final native proof: `python tools/affected.py --base HEAD` via the Windows build setup,
log `target/audit-fixes-n01-proof.log`: `== clippy: ok`, `== architecture: ok`
(55 passed), `== tests: ok`, `AFFECTED RUN PASSED: base HEAD, 8 crates, head bc7a17b3`.
All workspace packages passed formatting; the gate-driver regression passed 3 tests.
Existing ignored rehearsals were not run or counted as evidence. The focused read-only
gateway check also passed all 5 active cases after rebuilding its fixture in the same invocation.
Tutorial: `docs/tutorials/045-health-guard.md`; simulated pipe proves publication before
the device callback and refusal without resetting corrupt state. No production device writes.

### N02 — independently verified site exclusion

BUILT for the owner's selected refusal path: the ordinary installation refuses takeover until a site verifier
is configured; no local counter, replica, timeout or operator name establishes exclusion.
The optional injected verifier must bind durable site enforcement to the exact transition.
The existing local lease serializes contenders on one disk only. Sealed handovers participate
in generation selection after interrupted counter publication. Status no longer claims global
ownership from a local number. Existing tests remain; the single-gate test is explicitly local.
Proven cases: no-verifier refusal across separate disks/restarted CLI processes; unavailable
and wrong-owner proof; exhausted number; pending/cancelled verification and local contention;
verified fixture evidence sealed before counter publication. Production site exclusion and a
two-live-gateway partition rehearsal remain unconfigured, not claimed as verified HA.
The first affected run failed Windows Clippy on pre-existing `owner_reads` in the screen's
first-run module: an unused no-op left after private publication moved to the shared save.
Removed that no-op only; no permission checks or warning gates were suppressed. A fresh
affected proof is required before this finding's commit. N01's hosted matrix also failed
before any step ran (Actions run 45243260151); no job log exists, and the connector cannot
read its annotations. Linux/macOS evidence remains blocked pending that failure reason.
The CLI Parquet test correctly refused without its independent DuckDB runtime variable;
the existing `.build-tools/duckdb-venv` provides the policy-pinned 2.0.0 oracle. The rerun
sets that variable; the branch workflow now provisions the same existing fixture policy.
The real restarted-CLI takeover regression passed; no test assertion was relaxed.
The oracle's native DLL load was denied only under the sandbox; the exact Parquet test
passed with normal native permissions. Two independent onboarding processes also exposed
the existing five-second connection deadline: both admin requests closed at 5.015 s under
CPU contention; a single complete setup and both unchanged tests run serially passed.
Final proof uses native permissions and `RUST_TEST_THREADS=1` for independent fixtures;
concurrent attempts inside the N02 test remain concurrent. No application/test deadline,
password work factor or assertion changed. Parallel onboarding under contention is an
unresolved limit, not claimed repaired by the fencing change.

Final native proof: `target/audit-fixes-n02-native-proof.log`,
`python tools/affected.py --base HEAD`, native permissions and `RUST_TEST_THREADS=1`:
`== clippy: ok`; `== architecture: ok` (55 passed); `== tests: ok`;
`AFFECTED RUN PASSED: base HEAD, 4 crates, head fd51e8b1`.
All CLI cases passed (including restarted takeover refusal and independent Parquet readback),
15 health, 49 rules and 74 screen tests passed. No ignored tests ran. The configured site
verifier remains an integration capability, not a shipped or qualified HA mechanism.
