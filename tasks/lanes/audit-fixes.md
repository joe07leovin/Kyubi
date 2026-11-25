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
Order: N01, N02, N05, N03, N04, N15, N13, N14, N07, N11, N12, N17, N18,
then N06 after merging origin/main. Owner decision 2026-11-24: move N15 immediately
before N13 so local workspace dependency changes receive their actual consumer gate,
rather than an unrelated full-workspace run. N19 is owned elsewhere; N08–N10/N16 are not requested.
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

### N05 — one durable secret-store key

BUILT (native closure). Reuse `FileLease` and the private atomic publisher around first-use key
creation, re-reading authority under the lease. Busy initialization refuses promptly;
reopening adopts the winner. Existing-only reads cannot create or replace a missing key.
The fixed cipher-key format bounds reads; damaged authority and missing authority beside
retained secret files fail closed. No new dependency or key/ciphertext format is introduced.
Acceptance: deterministic two-process missing-key observations, explicit contention, two
distinct values decrypt after reopen; kill the owned initializer before publication and
ignore its partial temporary; preserve corrupt keys and values on real Windows read denial;
keep the existing Unix private-permission proof. Focused fixture proof passed; the
complete consumer gate passed as recorded below.
Tutorial: `docs/tutorials/039-set-up-ask.md`. All writes/failures use disposable fixtures.
The first read-denial assertion assumed `PermissionDenied`; the diagnostic confirmed actual
Win32 sharing violation 32, classified `Uncategorized` by the pinned Rust standard library.
The fixture now asserts that exact OS code and its exact propagated kind through both open
paths, retaining unchanged-key/decryptable-value assertions. No production error is accepted
as success and no application limit changed. Other focused cases passed on their first run.
The affected run exposed a real-clock test scheduling fault: the 20 ms first-run session
could expire during admin publication before its first assertion. The fixture now reuses
the existing injected test clock, verifies access before expiry, then advances to the exact
20 ms boundary and requires refusal. No product timing, password work or assertion was relaxed.
The late-contender fixture also resumes directly from both processes' captured absence,
so it exercises the initializer's under-lease recheck rather than reopening via the fast path.
Native socket inspection also found the TLS fixture repeatedly in IPv6 SYN-SENT while
its listener was IPv4-only. It now listens on its advertised `localhost`; DNS certificate
validation, deadlines, all 200 connections and the memory/lifecycle assertions are unchanged.
Focused native proof (`target/audit-fixes-n05-fixtures.log`): 8 secret-store cases,
the exact session-boundary case, and all 3 TLS cases passed. The TLS suite took 16.81 s
against 458.58 s with the mismatched listener. The earlier affected run is FAILED, not
partial proof: it was stopped after its session failure. Final gate is recorded separately
in `target/audit-fixes-n05-final-proof.log`; no ignored rehearsal is counted as evidence.
That final run FAILED in the unchanged installer CLI path: the existing timing probe
confirmed GET 200 then the admin connection closing without a response at 5.039 s.
`create_admin` performs the unchanged 600,000-round password hash and does not initialize
the secret store. The native/hosted audit gate now captures test-profile opt-level 1,
retaining debug assertions, work factors, time budgets, load counts and every assertion.
This is optimized-code qualification, not a repair or pass claim for the unoptimized
debug-build onboarding deadline; that existing hardware/load limit remains recorded.
Optimized qualification was stopped before tests when disk space was exhausted; it is
not a pass (`target/audit-fixes-n05-optimized-proof.log`). Other Kyubi build jobs were
also active. Stale generated caches and 40 inactive validation WALs were cleaned at the
owner's request; the live Windows service, saved-demo audit history, credentials and all
source/worktrees were preserved. Two fixture WALs lacked a verifiable LOCK and were left.
The resumed gate is `target/audit-fixes-n05-resumed-proof.log` with the same captured
optimized profile. Final native proof:
`== clippy: ok`; `== architecture: ok` (55 passed); `== tests: ok`;
`AFFECTED RUN PASSED: base HEAD, 32 crates, head d8257326`.
All 32 affected crates and their active integration/doc tests passed. Ignored rehearsals
were not run. The gate retained debug assertions, crypto work, deadlines and load counts.
Linux/macOS remain unverified: the hosted matrix failed before any step ran; it supplies
no executable platform proof. Unoptimized onboarding under contention remains the separate
limit described above, not a repaired behavior claimed by this key-initialization fix.
Isolated preparations and byte-for-byte source preconditions are retained outside build
cache under ignored `.audit-drafts/n03`, `n04`, `n12`, `n13` and `n14` in this worktree.
They are not applied or behavior-verified. N12 still needs integration with N11's eventual
changes; all drafts must preserve intervening edits and pass the same required gates.
The production change and this commit are N05 only. Continue with N03 after push;
do not treat preparation as a completed finding. Other worktrees and the live service
remain intact.


### N03 — encrypted upload before sealed acknowledgement

BUILT (native closure). Existing upload ports feed the existing document owner: usable site keys,
private encrypted digest-addressed content, then sealed document records, then acknowledgement.
Reuse the existing cipher/store and WAL append, including encrypted excerpts when telemetry
encryption is disabled. Watched originals stay operator-owned; only verified owned legacy
plaintext duplicates are retired after durable publication. Ask attachments reuse the same store.
Acceptance: actual Uploads port, missing/damaged keys and blocked WAL refuse without plaintext;
owned child is killed after acknowledgement and reopened with exact recoverable bytes; scan every
owned persisted file for a private marker; preserve older sealed bytes and verify bounded reads.
No cipher/record format, dependencies or production trust/configuration changes.
Tutorials: 039-set-up-ask.md and 040-plant-documents.md. Storage quotas/immutable publisher
concurrency are N04; incremental scanning N11; query allocation/admission N12; queue policy N17.

Focused native proof: `target/audit-fixes-n03-focused.log`, 18 document and 81 screen-owner
tests passed, including the real child kill/reopen, exact legacy sealed-byte preservation,
owned plaintext retirement, key-policy damage/refusal and retry after blocked sealing.
The compiler reported one unused import left by the change; it was removed before Clippy.
Scoped formatting passed (`target/audit-fixes-n03-fmt.log`). The mandatory affected gate
is pending; these are normal engine-port fixtures, not a browser/production-device claim.
N05's hosted run 45303158015 also failed before every matrix job's first step; there are
no executable platform logs. The owner has been asked for the unavailable failure annotation.
The first affected run (`target/audit-fixes-n03-proof.log`) FAILED Clippy's question-mark
lint in the missing-key branch. The branch now uses the equivalent `?` return, with no
change to refusal behavior. Its owned gate tree was stopped after that diagnosed failure;
already-exited children needed no termination. No other job/service was stopped. The fresh
complete proof is `target/audit-fixes-n03-final-proof.log`; not a pass until its final marker.
That second run passed Clippy but FAILED the numeric-constant architecture check on the
new KYD1 header/tag/overhead byte constants. They now follow the existing `ENCODED_*`
format-size convention, with unchanged values/format and no architecture rule or exception
list change. The exact unchanged numeric-format test passed against the corrected source
(`target/audit-fixes-n03-format-guard.log`). Its failed gate coordinator was stopped before
its owned Cargo tree, and exit was observed. The fresh complete gate is now
`target/audit-fixes-n03-closure-proof.log`; earlier failed runs are not proof.
That gate passed formatting, Clippy and architecture but FAILED one legacy-preservation
regression (80/81 screen cases): owner drop could return while the document worker held the
last read-side Arc, before its close published the final ACKED head. Upload sealing itself
had succeeded. Owner shutdown now explicitly queues stop, drains admitted work and joins
the existing worker. Drop reuses the same finish method. The regression deliberately retains
a second read-side Arc across shutdown; all original count and exact-byte assertions remain.
The focused native regression passed (`target/audit-fixes-n03-shutdown-regression.log`),
with no timeout, load or assertion relaxation. The complete fresh proof is
`target/audit-fixes-n03-shutdown-proof.log`; it is pending, not a pass yet.

Final native proof: `target/audit-fixes-n03-shutdown-proof.log`,
`python tools/affected.py --base HEAD`, exit 0:
`== clippy: ok`; `== architecture: ok` (55 passed); `== tests: ok`;
`AFFECTED RUN PASSED: base HEAD, 5 crates, head 659c37e8`.
212 cases passed including architecture and the five consumers' active tests; no ignored
tests ran. The forced shutdown regression passed in this complete run, with exact earlier
sealed bytes retained. Native Uploads-port/crash/reopen proof is recorded, not a browser or
production-device rehearsal. Hosted Windows/Linux/macOS jobs failed before executing steps;
Linux/macOS execution and the unavailable Actions failure annotation remain unverified.

### N04 — immutable content publication and captured storage admission

BUILT (native closure). Reuse the existing private encrypted store and FileLease: serialize the
existing-version check, storage admission and publication; verify an existing digest rather
than replacing its bytes. Keep direct uploads, watched imports, Ask attachments and legacy
adoption on one startup-captured storage policy. No accepted evidence is pruned.
Settings: documents.toml store_versions (entries) and store_bytes (logical encrypted bytes,
including framing and unfinished files); positive typed bounds, older configurations inherit
only the new shipped settings, activation on restart. Existing verified retries remain valid.
Acceptance: two same-name versions remain exact after receipt, hard process death and reopen;
third-version quota refusal precedes acknowledgement; byte/count limits, unfinished debris,
corrupt-existing refusal, publication contention and desired-policy edits before restart.
Use the actual Uploads/Ask ports and disposable encrypted stores. Reuse the N03 shutdown
barrier and crash fixture. Tutorial: docs/tutorials/040-plant-documents.md. Scoped consumer
gate required before commit; no cipher/record format, dependency or production-data change.
The first gate FAILED to compile three Ask unit fixtures: the added captured-budget
argument referred to `config` where those fixtures built the path inline. Each now binds
and reuses its actual fixture configuration path for the job, definitions and policy.
No product limit or test assertion changed. A fresh complete gate is required;
`target/audit-fixes-n04-proof.log` is failed evidence, not a pass.

Final native proof: `target/audit-fixes-n04-final-proof.log`, exit 0,
`== clippy: ok`; `== architecture: ok` (55 passed); `== tests: ok`;
`AFFECTED RUN PASSED: base HEAD, 5 crates, head 32aaabdd`.
216 cases passed, including 20 document and 83 screen cases. The same-name two-version
process-death/reopen, third-version refusal, captured policy, byte/count quota and immutable
retry checks passed; original N03 shutdown/legacy-byte and plaintext scans remain green.
No ignored tests ran, and no accepted version was removed or rewritten to fit a quota.
N03 is committed and pushed as `32aaabdd`; its hosted run 45319310294 also failed before
all three platforms' first step. Linux/macOS execution and browser/production-state proof
remain unverified. Continue with N15 before the local process dependency in N13.

### N15 — explicit ownership of non-Cargo inputs

BUILT (owner-approved prerequisite before N13). Added a reviewed ownership/check map
for settings, packaging, deployment, workflows and maintained tools; include every Rust
consumer transitively. Unknown behavior inputs, missing owners or empty checks refuse.
Only structurally identical external lock records plus existing local dependency-edge edits
qualify for narrow owner selection; external/unknown lock changes retain conservative scope.
Keep Git paths lossless (NUL separated, UTF-8), documentation-only edits free of unrelated
runtime checks, and fmt scoped to actual consumers. No production engine dependency changes.
Reuse the existing Helm assertions in a native Helm-only rehearsal, without starting a
service/container. Move existing portable role/NSIS assertions out of the Unix-only module;
retain its Unix integration cases. Keep catalogue builds on catalogue-owned changes.
Acceptance: actual document/screen config, installer, Helm, workflow and deploy selections;
unknown input refused through the normal command; local/external lock distinction, mixed
web/Rust, platform commands, Unicode/spaced/deleted paths and malformed maps. Tutorial:
docs/tutorials/047-check-a-change.md. Draft selector proof: 18 tests passed; native Helm
preflight passed both roles and eight forbidden values. Applied-tree proof is below.
The first applied gate FAILED existing packaging/tool checks: SBOM text was translated to
CRLF on Windows after hashing its LF representation; the data-folder guard found a copied
learning lookup and a test dictionary's direct lookup. Use byte-exact SBOM output/fixtures,
the existing collector data-folder helper, and actually ship only config/learning. The guard's
assertions/exemptions remain unchanged; its canonical-helper path is corrected after the
existing helper's earlier move out of base. No new engine dependency is introduced.
Git init also returned 128 without stderr in the fixture; standalone native init and the
exact line-ending fixture under build setup both passed. Its diagnostic now reports the
same strict zero-exit assertion with stderr, to diagnose the combined-suite failure.
The existing learning-file byte literal remains an explicit N17 policy item; N15 adds no
operating limit. The small folder fixes now select their genuine Rust consumers as well.
Confirmed Git cause: the build-setup fixture's patch/restore of real os.environ removes
empty native Windows values. A disposable probe observed native child True before,
Python mapping True after, native child False after for the presence of GIT_CONFIG_VALUE_0;
no value was printed. The fixture now injects an isolated environment object, preserving
all path assertions and the strict Git exit check. No Git configuration is changed.
Focused native proof: `target/audit-fixes-n15-components.log`, 53 Python/packaging cases
passed. The stale helper label now names collector; no guard assertion was removed or
weakened. SBOM verification/tamper checks pass with exact persisted-byte checksums.
The actual selector reports 11 Rust consumers plus helm/packaging/python; complete proof
is recorded in `target/audit-fixes-n15-final-proof.log`, not the earlier failed gate.
Final native proof exited 0: `== clippy: ok`, `== architecture: ok` (55), `== tests: ok`,
`== helm: ok`, `== packaging: ok` (11), `== python: ok` (43),
`AFFECTED RUN PASSED: base HEAD, 11 crates, head 2ec1c6a4`.
Totals: 523 Rust cases passed (including architecture); two existing ignored cases stayed
ignored. Python and packaging passed 54 cases; neither full-workspace nor ignored tests ran.
Final review preserved CR bytes in Unix Git paths and moved four strict nightly test IDs
with their unchanged assertions/statuses to the portable installer module; a regression
keeps their accounting intact. These Python changes ran in the final gate after Rust tests;
its Rust inputs stayed unchanged. An additional 25-case focused run passed, and the final
selector confirmed all 19 files still select those same 11 crates and three check groups.
Actual input selection rehearsal passed document/screen settings, installer/chart, workflow,
deployment and documentation-only cases. Helm lint/render covered both roles and eight hostile
values, with no service/container started; no ignored test was executed. There is no new
production data/command path or engine dependency. Existing data and credentials are untouched.
N04 hosted run 45321734212 failed on Windows, Linux and macOS before any step ran; annotations
are unavailable through the connector. Linux/macOS execution, Unix installer integration and
cluster/production-state proof remain unverified. Continue directly with N13.

### N13 — bounded concurrent update health output

BUILT. N15 is committed and pushed as `257a6960`; its local-lock owner selection was used.
Replace wait-before-drain with concurrent bounded stdout draining and child wait under one
captured deadline. Reuse the existing managed-child lifecycle, admission and no-shell launch;
kill and reap failed, oversized or timed-out probes before the synchronous runtime closes.
The new positive `probe_output_bytes` policy comes from update.toml; older installed settings
inherit only the new field, while invalid explicit limits refuse. No service or production
installation is changed by the fixtures. The meaning of retained status is N07, not this fix.
Acceptance: a valid answer larger than the pipe; overflow at two captured bounds; silent hang;
failed exit; malformed JSON without stdout disclosure; cancellation with owned PID reaping;
old settings and zero refusal. Normal update/rollback callers and active/data preservation
remain covered by the host suite. Tutorial: docs/tutorials/self-update.md, padded disposable
version through normal signed update/apply; literal Linux walkthrough remains unverified here.
Native final proof `target/audit-fixes-n13-proof.log` exited 0: `== clippy: ok`,
`== architecture: ok` (55), `== tests: ok`,
`AFFECTED RUN PASSED: base HEAD, 2 crates, head 257a6960`.
136 cases passed, including all 34 host tests; no ignored/full-workspace test ran. The
3 MiB valid answer finished; excessive output at both byte bounds, silence and failed exit
refused with the child absent; cancellation also killed/reaped its owned PID. Malformed JSON
never echoed its secret marker. Existing signed-update/rollback, kill-at-each-step, preserved
data and version-retention cases stayed green. Cargo.lock changed only the host's local
process-library edge; no external package or engine dependency changed. Storage/production
service managers were untouched. A bounded read-only Docker version check again timed out
after 10 seconds; Linux/macOS and the literal Linux tutorial remain unverified. No service
restart is claimed as a pipe regression test. Continue directly with N14.

### N14 — captured update-fetch deadlines and owned cleanup

BUILT. N13 is committed and pushed as `20cb5fd5`. Capture positive connect, idle and
whole-fetch budgets from update.toml; old settings inherit only these new fields. Cover
manifest, signature, program and storage under the same total deadline, with one leased
download owner through verification/staging. Move disk work off the async executor; an
outstanding syscall retains the lease after cancellation until its owned cleanup ends.
Only the fixed owned download directory is reconciled, without recursive deletion or links;
mounted/operator release folders and active versions/data stay untouched. Retain signature
verification before requesting the program, HTTPS and certificate verification.
Acceptance: real loopback TLS stalls at handshake/headers/body, a legal drip exceeding total
budget, excessive size, bad signature with no program request, cancellation/cleanup, and a
valid signed transfer kept through verification. No service/cloud operation is required.
Tutorial: docs/tutorials/self-update.md; applied-tree native gate pending.
First native gate FAILED: two architecture cases required an encoded-format constant name
and removal of the now-obsolete plain-write exemption. Only that exception is removed, as
the existing guard's "list may only shrink" rule requires; its predicates/assertions and
dependency rules are unchanged, and create_new refusal is retained. No exemption is added.
The drip case also exposed simultaneous outer/client timer readiness: a body-timeout result
could conceal expiration of the same total deadline. Total expiration now takes precedence,
including refusing success at/after it; no deadline, clock margin or assertion is widened.
All other host cases passed. The cleanup diagnostic occurred during panic teardown before
the fixture could await its owned cleanup; recheck that the corrected case finishes cleanly.
The focused command initially resolved the main checkout and Cargo refused before running
any test; corrected commands name the audit manifest explicitly. Compilation then required
an explicit async-result error type after the deadline branch; no assertion was changed.
Source review also found that a blocking worker could return an open file after dropping its
last lease owner. Returned file handles now carry that owner and close before it; a regression
checks the independent lease stays busy until the handle closes, then cleanup finishes with
active program/data unchanged. This bounds cleanup across cancellation, not just the syscall.
Focused native proof `target/audit-fixes-n14-fetch-regressions.log` passed all eight fetch
cases with original budgets/assertions, including drip expiry and returned-handle ownership;
cleanup completed without the prior teardown diagnostic. The obsolete-exception removal
touches the connectors' test inventory, so metadata selects 15 consumers for final proof;
no architecture predicate, assertion, permitted dependency or exception was broadened.

Final native proof `target/audit-fixes-n14-final-proof.log` exited 0:
`== clippy: ok`, `== architecture: ok`, `== tests: ok`,
`AFFECTED RUN PASSED: base HEAD, 15 crates, head 20cb5fd5`.
1,032 passing case executions include the 55 architecture cases executed twice and all 41
host cases; 31 existing ignored cases remained ignored. No full-workspace gate ran.
The applied-tree TLS failures, signature-before-program ledger, oversize, expiry, cancellation,
lease/cleanup and valid signed transfer all passed; no fixture budget/assertion was widened.
The production installation/service and existing data were untouched. Native Windows only:
Docker's client timed out, so no Linux container or macOS run is claimed. Latest hosted jobs
for N13 (`45334061029`) failed on all three platforms before any steps; these are not platform
proof. Literal Linux tutorial and production HTTPS deployment remain unverified.

### N07 — current runtime probes, separate from retained inspection

BUILT. N14 is committed and pushed as `3886e347`. Reuse private bounded framing,
immediate admission, existing filesystem-volume observation and the actual engine owners.
Expose an opt-in, read-only loopback observation through `kyubi service probe` with distinct
startup, liveness and readiness decisions; retain ordinary status/old update protocols.
Collector progress comes from its sealing loop and checked checkpoint outcome. Nexo checks
its actual bounded owner, registry and copy stores; an open sender/listener is insufficient.
Known storage failures refuse readiness and remain diagnosable without restart-as-repair;
terminated owners and listeners cannot revive from retained snapshots or late observations.
All probe/input/concurrency/progress/recovery/storage budgets are installation data. Helm
captures these in a ConfigMap and uses three typed exec probes, including startup recovery.
No public service port, engine-to-engine edge, evidence mutation or production restart.
Acceptance: real CLI malformed/oversized/stopped/stale replies and closed channel; valid slow
recovery vs hung owner; healthy idle sealer without invented readings; unavailable/full copy
store and registry save failure; bounded admission/cancellation through actual blocking work;
Helm both roles, separate probes and hostile values. Final affected proof passed below.
Tutorial: docs/tutorials/048-runtime-probes.md. Linux/macOS and real Kubernetes remain unverified.
Focused proof: all 8 shared supervision cases passed; Helm lint/render for both roles and
12 forbidden values passed. The Nexo suite passed 6 cases but its new failure fixture failed
before fault injection: the secondary SQLite connection used DELETE mode against the owner's
TRUNCATE journal (Windows I/O error 2570). Matching the actual journal mode fixed the fixture;
the unchanged refusal/persisted-state assertions passed in its focused rerun. No production
storage rule, deadline or assertion was relaxed. A raw workspace-wide fmt invocation hit the
Win32 command-length limit before formatting; use the existing affected driver's batching.
The existing real CLI first-run fixture now checks the live blocked setup process, kills and
reaps its owned child, then verifies readable stopped/stale-running status is never a probe
fallback. Its policy/command fixture is shared with the adversarial CLI wire cases.
The first complete gate was deliberately interrupted before test completion: review found
Tokio can poll ready work before an expired timer after a scheduling stall. The channel now
captures the deadline at acceptance, checks it before replying and after completion, and
refuses already-expired work without polling it. All nine focused supervision tests passed,
including a deterministic non-yielding late-result regression; no timeout was widened.
Final native proof `target/audit-fixes-n07-final-proof.log` exited 0:
`== clippy: ok`, `== architecture: ok`, `== tests: ok`, `== helm: ok`,
`== packaging: ok`, `== python: ok`,
`AFFECTED RUN PASSED: base HEAD, 78 crates, head 3886e347`.
2,083 passing Rust case executions include the 55 architecture cases executed twice;
53 existing ignored cases remained ignored. The 78 crates are the actual reverse consumers,
not a full-workspace run. All 54 Python/packaging cases passed; Helm lint/render passed both
roles and refused 12 forbidden values. Live first-run and adversarial CLI probes, healthy
idle WAL, slow recovery, stalled/stopped owners and unavailable storage passed unchanged.
The SQL simulator printed connection-reset diagnostics at wait_closed during deliberate
disconnects; its Rust contracts passed. Existing optional OpenSSL PDB linker warnings also
remain visible. No assertion, deadline or architecture predicate was widened or suppressed.
No installed executable/service, production connection or existing WAL/data was changed.
Windows native proof only; Linux/macOS, real Kubernetes and the Linux tutorial are unverified.

### N11 — bounded incremental document ingestion

BUILT. N07 is committed and pushed as `40a1a744`. Reuse the encrypted immutable
store, durable document receipts, existing parser/index and bounded filesystem readers.
Use one owned directory continuation with aggregate entry/byte budgets, bounded upload
admission and separate preparation/sealing owners; parsing must not hold the live read lock.
Accepted uploads stay owned after cancellation and drain before WAL closure. A bounded
receipt catalogue survives display eviction/restart; unknown versions refuse when full,
without deleting accepted evidence or resealing an evicted version. Metadata/hints and
attachment inventories have captured typed budgets. Older settings inherit new policy only.
Acceptance: many individually legal and changed files across tiny scan turns; invalid entries
cannot starve later roots; saturation refuses before acknowledgement; growth is bounded at
read; slow parsing leaves decisions responsive; cancelled uploads drain; old receipts remain
idempotent after restart/cache eviction; encrypted/legacy attachments preserve their names.
Run focused ingestion/owner cases, then the affected gate. No query redesign (N12), new
dependency, operator-original deletion, existing-WAL rewrite or production restart.
Tutorial: docs/tutorials/040-plant-documents.md; native proof passed below.
Focused native document preparation/settings proof passed 2/2 cases
(`target/audit-fixes-n11-ingest-focus.log`). The first affected gate found an unused
private attachment-name wrapper (no callers remained) and a collapsible conditional in
the scanner. Removed the wrapper and used the direct conditional; no lint was suppressed.
Its 55 architecture cases passed; this run cannot count as final proof because Clippy failed.
The byte-accounting review also found a missing modern metadata file consumed its entire
reservation before legacy metadata was read. The shared bounded lookup now returns the
actual bytes consumed, including zero for a missing file; a small-turn legacy-name case
guards compatibility without relaxing byte bounds. Latest hosted N07 run `45374770303` failed all three platform
jobs before any steps (`steps: []`); no hosted platform execution is claimed.
The consumer test build found the new WAL-head assertion lacked the existing `LogReplay`
trait import. Added that import in the fixture; the head-equality assertion is unchanged.
The focused all-target lint pass then exposed test-module placement and a nested test
conditional; moved the test module after production items and collapsed the condition.
`target/audit-fixes-n11-owner-focus-r2.log` exited 0: all eight affected crates passed
Clippy `-D warnings`, and all six owner regressions passed (3.77 s). These cover slow
parsing with responsive decisions, admitted cancellation/drain, many legal/changed files,
bounded read/invalid-entry continuation, restart/cache-eviction idempotence and both
encrypted and legacy small-turn attachments. No assertion or budget was widened.
The clean final gate is `target/audit-fixes-n11-final-proof-r2.log`; its fmt, Clippy and
55 architecture cases passed; its suite found one fixture encoding regression introduced
while preparing the draft: the original degree symbol had become mojibake. Restored the
entire fixture from HEAD with only helper visibility changed, preserving every assertion.
An escaped-byte diff of every changed line also found a damaged ellipsis in an existing
document error message; restored that source from HEAD with only the new test-module
registration added. No production logic or expected value is changed to obtain a pass.
The 89-case owner suite otherwise passed 88 cases, including all six new regressions and
the encrypted/crash/legacy workflows. Final proof must be rerun after the UTF-8 restoration.

Final native proof `target/audit-fixes-n11-final-proof-r3.log` exited 0:
`== clippy: ok`, `== architecture: ok`, `== tests: ok`,
`AFFECTED RUN PASSED: base HEAD, 8 crates, head 40a1a744`.
278 passing case executions include 55 architecture cases and all 89 owner cases;
no ignored tests ran. The original unit assertion and all six new owner regressions passed.
Load/refusal, changed files, bounded continuation, cancellation/drain, storage saturation,
receipt replay, missing/damaged keys, encrypted crash recovery and legacy workflows passed
through the existing CLI/engine paths; no fixture assertion or timeout was widened.
No dependency, stored format, operator original, existing WAL or production service changed.
Windows native only; hosted Linux/macOS still have no executed steps, and no real Kubernetes,
production filesystem capacity or literal Linux tutorial run is claimed.

### N12 — bounded document ranking and owned query admission

BUILT. N11 is committed and pushed as `60f25aa0`. Keep the existing embedding,
parser, encrypted store and sealed records. Replace clone-all/full-sort ranking with a
borrowed top-K heap; clone only winners, preserving exact scores and tie/order behavior.
Capture immutable per-version index chunks so ranking releases the metadata lock and a
publisher does not copy every passage. Report logical payload estimates honestly, not RSS.
Capture positive query byte/result/vector-operation/concurrency budgets from document
settings. Refuse over-budget work before embedding, without silently sampling the index.
Reuse process Admission before dispatch to a blocking worker; cancellation cannot release
its slot until the actual job finishes. Retain the N11 ingestion and receipt ownership.
Acceptance: compare against the prior full-sort oracle at several sizes, ties and result
limits; concurrent snapshots and publication stay exact; overflow/oversize refuse; a
cancelled blocked query at capacity one still refuses a second query until its worker ends.
Run focused ranking/owner checks, then the affected gate. No vector database, new service,
external dependency, format change, production connection or unrelated UI edit. Extend tutorial 040.
The first compile found the role had not declared its use of the existing process Admission
utility, plus an existing hub reader using the original three-argument view. Added the local
leaf dependency (the only lockfile change is that edge), retained the old view wrapper and
routed owned HTTP queries through the admitted view. No engine-to-engine edge or new library.
The ranking tests are registered once under the index module, where their private oracle
belongs; a duplicate top-level registration in the draft was removed before compilation.
Focused proof `target/audit-fixes-n12-focus-r2.log` exited 0: all-target Clippy passed;
three ranking/snapshot/budget regressions and the real owner's cancellation regression passed.
The oracle compares exact score bits/order at 4, 40 and 400 passages, including stable ties
and empty/full result counts. Eight concurrent readers retain their preceding snapshot while
publication shares unchanged passage chunks. A capacity-one cancelled request keeps its
actual worker slot until completion (0.48 s case); the next request refuses meanwhile.
These are unit-fixture measurements, not production throughput or measured resident memory.
Selector proof names five affected crates; final proof is pending in
`target/audit-fixes-n12-final-proof.log`. The local ignored empty asset-output directory was
prepared so Cargo can track it rather than repeatedly rerun a missing-path build; it embeds
the same empty asset set, changes no source and provides no browser/UI verification.

Final native proof `target/audit-fixes-n12-final-proof.log` exited 0:
`== clippy: ok`, `== architecture: ok`, `== tests: ok`,
`AFFECTED RUN PASSED: base HEAD, 5 crates, head 60f25aa0`.
All 229 case executions passed, including 55 architecture cases, 25 document cases and
90 owner cases; no ignored tests ran. The complete ingestion/crash/legacy workflows still
pass alongside exact ranking, immutable concurrent snapshots, over-budget refusal and
admission retained through cancellation. No assertion, timeout or dependency rule widened.
The only dependency change is the existing local utility edge; external lock entries,
sealed data, installed service and production connections are unchanged. Native Windows
only; Linux/macOS hosted execution, browser assets and plant-scale query capacity remain
unverified. Index bytes are logical payload estimates, not measured resident memory.

### N17 — captured operating policy and declared credential purposes

BUILT. N12 is committed and pushed as `aa6de069`. Close the audited fixed global
dispatch rate and field-name credential guessing with typed owner settings/declarations.
The document sealing queue and child-probe polling were already addressed in N11/N13.
Reuse the gateway limiter, declaration validator, credential resolver, shipped settings and
existing learning-pack reader. Capture rate/pack/read limits at start; older settings inherit
new policy from shipped data, while explicit zero/invalid declarations refuse.
Every consumer of the shared package description declares credential roles as data, with exact reference
field coverage and original per-field byte limits. A profile may override roles explicitly;
renaming a field must not change its purpose or grant a default password role.
Remove the fixed no-source sleep using the existing configured reload interval and cancellable
runtime timer, preserving synchronous preparation outside the runtime context.
Acceptance: non-default rate and target limits stay independent; loaded policy is captured;
renamed credential fields preserve purpose/limits; missing/unknown/duplicate roles refuse;
legacy read defaults and configurable learning input limits work; stop/setup remains usable.
Run focused tests, then the affected gate. No new dependency, protocol branch, live write,
production restart or credential/data migration. Extend the relevant existing tutorial.
The first lint build found two further metadata-helper consumers (notifications and write
suggestions) missing the new declaration. Both now declare their exact uses as package data;
the no-credential package has an explicit empty role map. No name-based fallback was added.
Focused proof `target/audit-fixes-n17-focus-r2.log` exited 0: all 19 affected crates passed
all-target Clippy, and 20 focused case executions passed. These include all seven metadata
consumers, renamed/missing/unknown/duplicate credential declarations, inherited/captured rate
with zero/negative/overflow refusal, independent global/point limits, actual pack byte limits,
legacy screen defaults, captured revisions, and all five first-run handover/cancellation cases.
Existing legacy policy-byte assertions and target/safety ceilings are preserved. The only
test changes outside these regressions supply the newly required declaration fields.
Tutorial: docs/tutorials/039-write-path.md. No external dependency or stored-log change.
Final proof is pending in `target/audit-fixes-n17-final-proof.log`; it selects 19 crates.
Build space was recovered only from two verified idle compiler-fixture output profiles,
under the existing Cargo leases and timestamp/no-link checks; fixture sources, active debug,
production installation and all WAL/data remain intact.
The first gate passed all 447 affected-suite cases, but its architecture guard rejected the
obsolete numeric-constant exemption for the removed SLICE timer. Removed only that stale
exemption; the guard and its predicates are unchanged. Review also found that a legacy
profile removing a reference retained its inherited purpose. Inherited declarations are now
validated against the original form and projected onto retained reference fields; explicit
overrides remain exact and new reference fields require a declaration. The existing profile
inventory regression now covers removal, explicit unused roles and renamed references.
That gate is superseded; the corrected source requires fresh focused and final proof.

Final native proof `target/audit-fixes-n17-final-proof-r2.log` exited 0:
`== clippy: ok`, `== architecture: ok`, `== tests: ok`,
`AFFECTED RUN PASSED: base HEAD, 23 crates, head aa6de069`.
1118 Rust harness case executions passed; 32 existing ignored cases stayed ignored.
The 55 architecture cases ran twice; compile-time read-only fixtures, native first-run/setup,
company/no-pack schemas, real PLC4X Modbus host, publishing outage/restart, audited writes,
all 92 role cases, all 28 SQL helper cases and installed native destinations passed.
The focused legacy-profile regression also passed (`audit-fixes-n17-profile-focus.log`).
No assertion, timeout or architecture predicate was widened; no dependency or stored format changed.
The guard's obsolete removed-timer exemption was deleted, not expanded.
Known simulator wait_closed connection-reset diagnostics remained visible during forced disconnects.
Only idle compiler caches were reclaimed under locks; production, source, logs and WAL/data stayed intact.
Windows native only: latest hosted run `45391071129` failed all three platform jobs before any steps.
Linux/macOS, real Docker databases, browser assets and production capacity remain unverified.

### N18 — explicit SQL transport and required transaction lifecycle

BUILT. N17 is committed and pushed as `149f8348`. Reuse the shared Planned
transaction coordinator, SQL plans, existing protocol drivers and installed contract suites.
Separate required transport statements/scalars from required prepare/begin/put/commit/rollback;
keep genuinely optional parameter/body/schema capabilities explicit and validate plan support
before schema/row operations. Require an explicit profile-aware constructor; refuse a missing
row lifecycle before connecting. Remove the HTTP transport's dummy row-transaction operations.
Acceptance: an incomplete transaction implementation does not compile; missing plans and
unsupported bound plans refuse before schema/row statements; ordered writes, rollback, ambiguous commits,
replay, hostile parameters and context/site projections retain their existing assertions.
Exercise actual native PostgreSQL and MySQL consumers through their installed contract suites,
then the full affected gate. No trait-per-method framework, new dependency, engine edge, wire
or stored format change. Nothing new for an operator to try: this is an internal Rust adapter
boundary; valid existing package/profile workflows remain the acceptance path.
Focused proof `target/audit-fixes-n18-focus.log` exited 0: all nine affected crates
passed all-target Clippy, and the early missing-plan/unsupported-bind regression passed.
The fixture validates its settings first and panics on any attempted connection or statement,
so a different validation refusal cannot masquerade as the intended boundary check.
Only a verified idle compiler profile was reclaimed under the existing Cargo locks and
process/timestamp/path checks; other source, logs and all production/WAL/data were preserved.
Final proof is pending in `target/audit-fixes-n18-final-proof.log` (nine affected crates).

Final native proof `target/audit-fixes-n18-final-proof.log` exited 0:
`== clippy: ok`, `== architecture: ok`, `== tests: ok`,
`AFFECTED RUN PASSED: base HEAD, 9 crates, head 149f8348`.
All 201 Rust harness case executions passed; 0 ignored cases ran.
The incomplete Database implementation fails compilation as intended; the missing-plan/bind
regression, ordered rows, rollback, ambiguous commits, exact replay and site/context projections
passed. Actual native PostgreSQL and MySQL consumers passed installed protocol-simulator
contracts; SQL Server, HTTP-SQL and the other metadata consumers passed too.
No assertion, timeout, architecture predicate, dependency edge or stored/wire format changed.
No real plant connection, installed service or existing data was changed.
Known simulator wait_closed diagnostics remained visible during deliberate disconnects.
Nothing new for operators to try: only the internal Rust adapter capability boundary changed.
Windows native only; real Docker databases, hosted Linux/macOS and production capacity are unverified.

### Add-on — provider-neutral Ask contract

BUILT and pushed as `5eea7f7e` (owner-approved scoped proof). Extract the drafting interface and its bounded checking loop to
`kyubi-ask-contract`; keep HTTP/process implementations and reviewed provider loading in
`kyubi-ask`. Documents and production consumers use the contract; the executable injects
the provider factory. Preserve limits, serialization, correction/fallback, citation checks
and independent site verification. No new third-party dependency or engine-to-engine edge.
Acceptance: standalone Documents builds/tests without the provider; no-provider reads/search
work and drafting refuses; architecture forbids direct/transitive engine provider dependencies
and production provider selection outside the executable. Existing provider tests retain their
assertions. Nothing new for operators to try: an internal dependency boundary only.
N06 is preserved separately in checkpoint `65695ee16aa605dfb120e7b02cc8f979064313cd`;
its native HTTP/browser closure remains unfinished, not included or claimed by this add-on.
All 541 external lock records are unchanged; only the new local contract package is added.
The unchanged selector expands a new package to 113 crates. Owner decision 2026-11-24:
scope is the changed crates through tools/affected.py plus the new architecture guard;
no full-workspace run. The recorded proof below uses the affected selector and check functions
for the source-change dependency closure, with all external lock records verified unchanged.

Result (this commit; native Windows):
- Provider-neutral DTOs, bounded checker and validation helpers moved without re-exports;
  the original DTO/checking implementation is byte-identical. HTTP/process code stays outside.
- All production consumers use the contract; the executable injects the reviewed factory.
  Both factory and site verifier can be supplied without replacing either capability.
- Standalone Documents: 26/26 tests pass, including no-provider read/search and explicit refusal;
  its normal dependency tree contains no provider, reqwest or hyper.
- `audit-fixes-ask-contract-scoped-proof-r3.log`: fmt 18, Clippy `-D warnings` and architecture
  56/56 pass; `== tests: ok`; `SCOPED CHECKS PASSED: 18 crates`.
- 1,058 Rust harness case executions pass; 31 existing ignored cases stayed ignored.
- Initial test compilation found missing factory arguments and stale helper imports; fixed
  at the callers. No assertion, timeout, architecture predicate or external dependency changed.
- Nothing new for operators to try. Real AI services, hosted Linux/macOS and production not tested.
- Standard gate is unchanged. Owner approved scoped proof; remote audit-fixes HEAD verified
  as `5eea7f7e7a4df698e1377f3e23fc1b9040735e7c` after push.


### N06 — owned change admission and bounded terminal history

In progress. N18 is committed and pushed as `44d522fc`. Fetched and merged origin/main
before editing (`1b63d0b3`, documentation-only merge, no conflicts). Reuse process Admission,
the access-WAL owner, existing work/draft cleanup and normal CLI/engine ports.
Capture active change capacity in typed screen settings; acquire before consuming a valid
review, and keep the slot through actual sealing, execution and cleanup after caller loss.
Keep active progress entries; retain only the configured number of terminal results in
completion order. Derive identities from sealed access positions so restarts cannot reuse
a job counter. Missing/failed progress never proves no effect and never permits automatic retry.
Acceptance: capacity-one blocked work refuses a second apply without consuming its review;
the first handle stays queryable after disconnect; completion at capacity cannot evict active
work; terminal ordering, cancellation during sealing, panic/audit failure, caller isolation
and restart with independently observed effects are exercised. Preserve explicit approvals,
policy/expiry, stale edits, retry guarantees and existing data. No new dependency, engine edge,
service, wire/stored format or production restart. Run focused regressions and affected proof.
The shared browser change helper now treats missing/failed progress, lost acknowledgement
and wait expiry as unconfirmed, never as proof of no effect. All nine feedback consumers
reuse one formatter, so a provider-settings form cannot say "Nothing was changed" for an
ambiguous accepted change. No layout, CSS, theme, API or automatic resubmission change.
Focused TypeScript and component proof passed (9 cases). The first native focused run
passed 6/7; the restart fixture attempted to close ports still held by asynchronous mapping
preparation. Its own shutdown now atomically obtains sole ownership before closing/reading
the real access WAL, with a bounded wait; existing test assertions/timeouts are unchanged.
The first affected architecture run passed 54/55: the new test-only fixture lacked the
repository's `_tests.rs` suffix and was scanned as production. It is now named correctly;
no architecture predicate or exemption changed. Corrected final proof remains pending.
The first full native run also caught two existing caller-policy assertions: the draft had
kept a review after a wrong caller tried it. Restored the original invalidation policy;
only a valid owner's capacity refusal retains its review. Neither assertion was changed.
Web lint rejected narrowing the live AbortSignal getter across awaits; the helper now
re-reads it through a local function, with no lint-rule suppression. Corrected native
Clippy and all 55 architecture cases passed; final gate `audit-fixes-n06-final-proof-r2.log`
is running. Nothing was deployed or written to an actual source.
R2 passed the original caller-policy checks and 55 architecture cases, but its hostile
raw-HTTP case received an empty reply for an expected 413. The HTTP adapter dropped a
socket with unread rejected input. It now half-closes the completed response and discards
remaining input under the existing total connection lifetime, retaining admission throughout.
A targeted real-listener test requires the exact 413, zero engine reads, retained connection
ownership until peer close, then released admission. No body limit, timeout or old assertion
was widened. R2 web proof is still running; corrected final native proof is still required.


Restored from the preserved checkpoint after the separate Ask-contract commit 5eea7f7e.
The HTTP close fixture now sets connections, in-flight calls and per-caller calls consistently
to one; the first attempt failed settings validation before exercising the connection.

Owner sequencing/resource decision 2026-11-24: finish N06, then N08, N09, N10 and N16,
one finding per commit and push, recording finding / what changed / commit. Their closure
criteria are in docs/reviews/system-audit-2026-11-23.md. N19 remains excluded.
Do not start Cargo until the owner says the laptop is free. The earlier N06 focused build
was stopped at this decision, so it supplies no completed result. Its edits and prior proof
are preserved; unrelated release builds were left untouched. No new Cargo run was started.
Owner subsequently instructed "Proceed"; resumed the N06 scoped gate in
`target/audit-fixes-n06-final-proof-r3.log` (five affected crates plus web).
Browser fixtures now reload after stored-theme changes, explicitly request the recovery key,
and declare their configured local Ask capability through the existing contract fixture.
These correct setup preconditions without changing any assertion, timeout or production UI.
The fixture's request type uses LookQuery rather than a forbidden type assertion; focused
ESLint passes. Final native/browser proof is still required before the N06 commit.
Final review traced the HTTP deadline wrapper: a typed timeout can precede delivery of a
handle even after engine admission. Submission timeouts therefore remain unconfirmed too;
the regression preserves definite capacity refusal and proves no automatic resubmission.
Focused ambiguity/feedback proof: all 10 cases pass with Vitest's isolated thread worker
(`audit-fixes-n06-ambiguity-threads-diagnostic.log`). The first attempt was blocked by sandbox
file access; the normal-access fork pool then failed worker startup before any test ran.
No timeout, assertion or checked-in pool setting changed. This diagnostic is not substituted
for the required normal web gate, which remains pending after native compilation.
R3 passed all 56 architecture checks, but the new HTTP fixture still failed before listening:
application capture also refuses multiple identities when per-caller equals total in-flight
capacity. The one-caller connection fixture now contains only Alice; all limits, assertions
and timeouts stay unchanged. This fixes fixture setup, not the production fairness policy.
R3 also revealed an unsupported local dev tool: Node 22.20.0 is below the locked jsdom
31.0.1 / XML serializer minimum, 22.22.2. Staged official Node 22.23.5 after verifying its
published SHA-256 and selected it with an ignored worktree-local build-tool junction.
No package, checked-in tooling policy, test timeout or assertion changed. The superseded
R3 web subtree was stopped; R3 is FAILED, not counted as closure. All seven owned-change
regressions and all 99 screen cases passed there. Corrected focused and final proof follows.
The worktree-local Node selection used a nested preflight, which changed compiler discovery
environment and triggered extra rebuilds. Stopped that superseded focused compilation before
claiming a result; removed only its verified junction and upgraded the existing ignored root
Node cache in place, keeping the old cache as a backup. The original single preflight and
Cargo target remain in use. Corrected final gate: `audit-fixes-n06-final-proof-r4.log`.
R4 passed the corrected HTTP regression, all seven owned-change regressions and all 99 screen
cases. Its unchanged shared destination suite exposed a fixture unit mismatch: average batch
latency divided by today's batch limit is not the learned per-record latency after batch sizes
change. The fixture now obtains that baseline through a test-support-only accessor; a
deterministic regression demonstrates the old stimulus can fail to introduce a rise, while
four times the real measured baseline does. Production adaptation, every existing assertion,
phase count and deadline remain unchanged. This shared fixture change needs its consumer gate.

2026-11-25: the focused adaptive regression passed (1/1, no ignored cases), recorded in
`target/audit-fixes-n06-fixture-only.log`. The persistent R5 worker records its exit status in
`target/audit-fixes-n06-resume.result`; previous interrupted focused builds supplied no result.
`target/audit-fixes-n06-final-proof-r5.log`: formatting for 27 affected crates, Clippy with
warnings denied for that set, and all 56 architecture checks passed. The owner stopped the
remaining verification on 2026-11-25 and instructed an immediate `N06 WIP (not gated)` commit
and push. Only this lane's verification process tree was stopped. Final affected Rust tests
and web checks are incomplete; N06 is WIP, not BUILT or gated. Native linking also reported
missing OpenSSL debug symbols (LNK4099); no new product assertion failure was observed in R5.
Owner exception to rule 16: push this WIP now; no more full gates on this laptop and no more
Cargo builds except one quick check before a push. Next work is only the queued cloud-session
e2e-path test, using the walk on origin/main-work/cloud-walk; N08/N09/N10/N16 are deferred.

2026-11-25, Linux cloud gate (N06 closed): `python3 tools/affected.py --base 5eea7f7e` on 9844d497,
27 crates: fmt, Clippy -D warnings and architecture ok; tests 909 passed, only the expected
`run_kokonoe` storage refusal failed; web lint/type check ok, Vitest 256 passed / 4 skipped, Cypress
binary absent (cannot download here). The three tests R5 left unproven pass. N06 is BUILT.
The WIP stays one published commit (no history rewrite); its five parts map to their tests:
admission from `change_workers` (refuse at capacity, review kept); ownership through disconnect
(`owned_changes_survive_a_lost_caller_while_the_intent_is_still_sealing`); no eviction of active
handles and bounded terminal history in completion order (`owned_changes_retain_active_handles…`,
`…reap_by_completion_order…`); honest unconfirmed (`change.test.ts`, `changeFeedback.test.ts`).

| Finding | Commit | What | Proof |
|---|---|---|---|
| N06 | 9844d497 + this | owned change admission, bounded terminal history, unconfirmed | 909 Rust pass, 256 Vitest |
| merge | 700be55e | origin/main merged, both sides kept | workspace Clippy, architecture 57, documents+screen 162, Vitest 341 |
| N09 | 90310587 | WAL snapshots share chunks, never copy the retained index | kyubi-wal 161, collector+sink-process 183, workspace Clippy; full affected run skipped (11 GB free) |
| N08 | (this) | refusing engine never stops others/governor; Watch sees a stalled step from outside; bounded stop hands an unfinished engine back and closes every other log; guard registered first; `stop_ms` setting | engine+health+rules 82, architecture 57, workspace Clippy |
| N10 | (this) | screens view = one revision of every semantic input (config, collection, rules, captured schema and dictionary, configured sources, mapping); mapping read once, bounded by `mapping_bytes`; reviews checked against it | screen+front-door 168, architecture 57 |

