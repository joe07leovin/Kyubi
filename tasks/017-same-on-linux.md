# 017 — Kyubi behaves the same on Linux as on Windows
Status: BRIEF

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

## Review
