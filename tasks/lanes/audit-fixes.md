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


## IEC 104 follow-up to laptop re-check 2026-11-14 11:40

Branch: `main-work/iec104-audit-fix`, from origin/main `5cad80b`.
The healthy shared-suite fixture (`Mode::Unknown`) sent type 200 at CASDU 1 / IOA 1,
which is precisely its selected point. Reporting EncodeFailure was correct, but
that deliberately bad reading cannot be ordinary reference traffic. The old fix
changed the unit-test expectation without separating the healthy contract fixture.

Restored the undecoded-address/loss fix. Healthy Unknown/UnknownReconnect fixtures
now send the undecoded object at unselected IOA 2; a separate UnknownSelected mode
keeps the original IOA 1 fault and proves exactly one EncodeFailure, no notice or
reconnect, followed by continuing readings. The original healthy/no-gap and real
reconnect tests remain unchanged. The shared qualification runner and its checks
were not altered or weakened.

Validation: `cargo test --locked -p kyubi-iec104 --lib` passed all 22 tests;
`cargo clippy --locked -p kyubi-iec104 --all-targets -- -D warnings` passed; scoped
format and diff checks passed. The exact requested installed test was attempted:
`cargo test --locked -p kyubi-iec104 --test conformance iec104_package_passes_unchanged_shared_suite -- --exact`.
It cannot reach collection here: shared installed conformance rejects this host's
WAL directory with `Open(UnsafeStorage { filesystem: "overlay", ... })`. A disposable
Docker named volume also reports overlayfs, so it supplies no trusted alternative.
No unsafe-storage override was used. **The full installed test is not claimed as
passing; it still needs a laptop run on trusted local/block storage.**
