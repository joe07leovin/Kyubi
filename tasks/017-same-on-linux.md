# 017 — Kyubi behaves the same on Linux as on Windows
Status: DONE

## Brief
Goal: owner decision 2026-11-12. The first full test run on Linux (a cloud machine: 1510 pass,
94 fail) showed 76 failures from that machine's overlay storage, which Kyubi rightly refuses,
and three real differences. Fix the three before adapters are built in batches on Linux (2a3a6).
Change:
1. Kafka, a product bug on every OS: after a delivery confirmation the next send can meet a
   full local queue, because the client wakes the waiter before it frees the slot (reported at
   crates/kyubi-kafka/src/lib.rs, queue capacity = window, QueueFull treated as an error).
   Make local queue saturation bounded backpressure: keep the unsent record, keep per-key order
   and the declared window, wait no longer than a limit that comes from the manifest or policy,
   then fail with the existing cause. Nothing is marked sent before the broker confirms.
2. Fingerprinting an executable uses its own byte budget from config/host-defaults.toml, not
   the admission capacity (tests passed 1,000,000 bytes; a Linux Python is 30 MB). When the
   budget is exceeded the message says so with both numbers, through the existing failure
   kinds (the error code library is a later task). No literal budget in code or tests.
3. The mapping workbook is byte-identical on every OS: pin the ZIP platform metadata where the
   workbook is written (kyubi-mapping-xlsx), so the existing Windows goldens stay unchanged.
4. Three kyubi-bin mapping_review tests failed on Linux with "history record was not sealed" /
   no "Stored 1". Establish the cause. If it is only the refused storage, say so in Result; if
   not, fix it here.
Reuse (rules.md 11): the existing window, position and backpressure code in the sink contract;
the existing bounded reader in kyubi-fs; no second queue, reader or zip writer.
Don't: weaken or bypass the storage check for the log, anywhere, tests included; the error
code library; new adapters; CI workflow files; context/ packs; data/; tools/local-demo.ps1.
Check (rules.md env vars; build first, start Docker only for the smoke):
- `cargo fmt --check`; clippy -D warnings on touched crates
- `cargo test -p kyubi-kafka -p kyubi-sink-process -p kyubi-fs -p kyubi-core -p kyubi-bin
  -p kyubi-mapping-xlsx -p kyubi-mqtt`, including new tests that need no broker and no
  particular OS: a client that reports a full queue N times after each confirmation delivers
  every record once, in order, inside the window, and fails with its cause when the limit
  passes; a 30 MB executable is fingerprinted and one over the budget is refused by name; the
  workbook's ZIP platform bytes are the pinned value
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `python tools/smoke/run.py` with Docker and Java: 14 PASS, 0 SKIP, 0 FAIL
- Result lists the exact test names the reviewer should have re-run on Linux

## Result
Commit: `task-017-linux-portability` (this task's commit).
Changed: Kafka retains each encoded record through bounded queue admission using the existing ordered window and policy deadline; runtime hashing uses captured `packages.executable_bytes`; the existing bounded reader reports actual/limit bytes and filename; workbook ZIP host metadata is pinned to DOS without recompression or changed Windows bytes.
Check output: fmt PASS; all-targets Clippy -D warnings on kafka/config/core/fs/bin/mapping-xlsx/source-process PASS; requested crate suites plus config 712 PASS, 0 FAIL, 2 ignored (not run); explicit adapter_agnostic PASS; native smoke build PASS.
Check output: Java/Docker `KYUBI_SKIP_DOCKER_TESTS=0 python tools/smoke/run.py --no-build`: 14 PASS, 0 SKIP, 0 FAIL; containers removed, volumes 33 -> 33. Logs: `%TEMP%/kyubi-017-{clippy,tests,guard,build,smoke-final}.log`; temporary Windows build environment: `%TEMP%/kyubi-017-env.ps1`.
Mapping diagnosis: all three tests reach mapping_commit::commit -> mapping_history::append -> WalWriter::open -> recovery's trusted-filesystem check; overlay returns UnsafeStorage before locking/appending, wrapped as "history record was not sealed" and no "Stored 1". All three PASS on NTFS; no storage admission changes or bypasses.
Linux rerun (kyubi-kafka): `tests::queue_full_after_confirmation_keeps_order_and_window`; `tests::queue_full_deadline_preserves_cause_without_confirmation` (broker/OS independent).
Linux rerun (kyubi-config): `installed_sources::tests::executable_fingerprint_uses_own_budget_and_reports_oversize_by_name` (30 MiB fixture; budget+1 refused with both numbers and name).
Linux rerun (kyubi-mapping-xlsx): `portability_tests::workbook_zip_platform_is_pinned_without_changing_windows_bytes`.
Linux rerun (kyubi-bin, TMPDIR on verified local/block storage): `mapping_review::tests::first_import_accepted_and_history_record_matches`; `mapping_review::tests::stale_base_refused_when_another_commit_lands`; `mapping_review::integration::reviewed_answers_apply_import_show_and_save_agree`.
Problems: Linux execution remains for review; older development settings lacking the new required policy field are not migrated. Owner stores and concurrent documentation edits untouched. Native dependency linker warnings remain in the test log; tests passed.

## Review
Verdict: DONE (r1). Commit 5903c7e. Run here on Windows: fmt, clippy on the seven touched crates,
712 tests (0 failed, 2 ignored) including the two queue tests, the 30 MiB fingerprint test, the
workbook platform test, the three mapping_review tests and adapter_agnostic; smoke run with Docker
and Java: 14 PASS, 0 SKIP, 0 FAIL, volumes 33 -> 33, smoke temp folders 66 -> 66.
Read in the diff: the queue wait is bounded by half the policy ack timeout and retries at the
policy idle interval, nothing confirmed early; the storage check is untouched; zip 9.2.0 differs
between OSes only in the platform byte for this workbook (file mode 0o600, no folders).
Still owed, not blocking: the Linux re-run of the tests named in Result, plus the existing workbook
golden tests that failed there (the new test alone cannot prove byte identity on Linux).
Found: a plain build no longer works on this laptop; the checks needed the builder's temporary
Perl/CMake/OpenSSL set-up under %TEMP% and target/task-017-*. To be made repeatable in 018.
