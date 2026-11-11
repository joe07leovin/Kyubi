# 007 — IEC 60870-5-104 read as a native installed package
Status: BUILT

## Brief
Goal: WANT.md Next #2a. A clean-room Rust IEC 104 client shipped as an installed package; the
engine, host and core do not change. Decided 2026-11-11: no external 104 crate (the only MIT one
is pre-1.0; lib60870/roboplc are GPL/non-commercial); the simulator is an in-repo Rust test
server; a Docker interop test against lib60870 is a later task, not this one.

Change:
1. New crate `crates/kyubi-iec104` (workspace member, binary `kyubi-iec104-adapter`) built like the
   OPC UA package: `--package-manifest` emission, `package::serve`, setup.toml / source-setup.toml /
   package-security.toml, namespace `iec104`. Contract source-v3 / manifest-v1 (the credential-free
   contract PLC4X uses): the package declares no credentials; TLS client certs are certificates in
   the package data folder (ADR 0039 #6), not credentials. No edits to kyubi-core,
   kyubi-source-process or kyubi-bin; the only engine-side change is the bundled catalogue data.
2. Codec + link layer from the standard: APCI U/S/I, k/w windows, t0–t3, STARTDT/STOPDT/TESTFR;
   ASDUs M_SP/M_DP/M_ME(NA,NB,NC)/M_IT/M_ST/M_BO, each with and without CP56Time2a; C_IC_NA_1.
   CP56Time2a → `source_time_ms`; quality bits → QualityClass (IV→Bad; NT/SB/BL/OV→Uncertain),
   raw quality byte in `status`; lossless payload per type id. Unknown type ids (decided 2026-11-11,
   owner): ignored with no event in Collect and skipped in Browse; Setup refuses them, so no selected
   point can be lost, and source-v3 has no nonfatal notice (ConnectionFailure stops collection).
3. Behaviour: on every (re)connect STARTDT then general interrogation; COT 3 (spontaneous) and
   COT 20 (interrogated) values are readings in arrival order. Every disconnect, failed connect or
   t1/t3 expiry emits `WireEvent::Gap` (Disconnected / Silence) for every selected channel before
   reconnecting. Redundancy group = ordered endpoint list per connection; one active STARTDT link,
   failover on loss (with its gap). Settings: endpoints, CASDU, k, w, t0–t3, acknowledge_insecure.
4. IEC 62351-3: TLS 1.2+ via tokio-rustls (in the tree), client certificate required, server
   trust from the package data folder, same notices/store conventions as the OPC UA package.
   Plain TCP only with an explicit `acknowledge_insecure`, as OPC UA does.
5. Points through Setup: channel fields IOA + type id (+ CASDU), address `casdu/ioa`. Browse =
   one general interrogation, listing the IOAs/types that answered, so Setup can import them.
6. Simulator: clean-room 104 test server in the crate's tests (spontaneous events with CP56Time2a,
   interrogation, forced disconnect, TLS). Package qualified by the UNCHANGED shared suite with
   its own cases file; packaging `connectors/native-iec104/{package.ps1,rating.toml,README.md}`.
7. Tests: codec round trips (proptest); gap on disconnect and on silence; interrogation after
   reconnect; quality mapping; redundancy failover; wrong client certificate refused.

Don't: commands/writes (WANT #4), change the host/core/contract, UI, Docker, GPL code or vendoring.
Add no checks this Brief does not list. Don't stop at a partial slice.

Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-iec104 -p kyubi-source-process -p kyubi-config`
- `cargo test -p kyubi-core --test adapter_agnostic` (kyubi-iec104 is an adapter crate, not listed)
- Shared conformance suite run with `KYUBI_SOURCE_CONFORMANCE_CASES` for the 104 package against
  the in-repo server (connectors/tests/conformance.py or its Rust case file) passes
- `git grep -n -E "lib60870|iec104 =|iec60870" -- Cargo.toml 'crates/*/Cargo.toml'` empty

## Result
Commit: task-007-iec104-review-fixes (stable Git tag for this review-fix commit; baseline fd55198).
Changed: Selected monitoring values retain every COT; test-flagged values become Uncertain without changing payload, source timestamp or raw status. Regression covers periodic/background/requested/group and T/P-N flags.
Changed: Per owner decision, unsupported types produce no collection event/gap and are skipped in Browse. Startup/GI unsupported types, real disconnect/reconnect and completed Browse are covered; no host/core/contract changes.
Changed: Skipped/control ASDUs drain within the existing pull deadline so queued readings do not trigger host idle backoff; no settings or rate thresholds changed. README matches behaviour.
Check output: cargo fmt --check PASS; cargo clippy --workspace --all-targets -- -D warnings PASS.
Check output: cargo test -p kyubi-iec104 -p kyubi-source-process -p kyubi-config PASS (111 passed, 0 ignored; includes 20 adapter tests and installed-package qualification).
Check output: Unchanged shared conformance PASS with unsupported startup/GI types through the real host, supplied KYUBI_SOURCE_CONFORMANCE_CASES, durable WAL and independent readback; focused qualification measured 30.72 sealed values/s against the unchanged 5 values/s declaration.
Check output: cargo test -p kyubi-core --test adapter_agnostic PASS; forbidden dependency grep empty (exit 1). Logs: TEMP/kyubi-007-final-{fmt,clippy-2,scoped-2,boundary,conformance-2}.log.
Problems: None blocking. Physical RTU/external interop, Docker and non-Windows execution remain unverified/deferred per Brief; release catalogue remains outside this task.

## Review
Verdict: REDO
Checks: fmt, clippy -D warnings, iec104/source-process/config tests (17 adapter tests + unchanged shared
conformance against the in-repo server), adapter_agnostic, forbidden-dependency grep: all pass. Crate
matches Brief 1-7; no host/core/bin change. Two behaviour fixes before DONE:
1. `Active::accept` drops every Values ASDU whose COT is not exactly 3 or 20 (periodic 1, background 2,
   requested 5, group interrogation 21-36, and any frame with the T/P-N bits set) silently. WANT "no silent
   data loss": accept every monitor-direction COT for a selected point as a reading; T bit set => quality
   Uncertain (status keeps the raw byte). Test: periodic + test-flagged values arrive as readings.
2. Unknown type id => a gap on every channel plus ConnectionFailure, and Browse fails Unsupported. Devices
   send M_EI_NA_1 (70) after STARTDT and M_ME_ND_1 (21) in GI, so this misreports every connect and makes
   Browse unusable. Unknown ids never address a selected point (Setup refuses them), so: no gap, no
   notice (owner decision 2026-11-11: ConnectionFailure is fatal in the host and source-v3 has no
   nonfatal variant; no core change), Browse skips them and lists the rest. Test: unknown types at
   STARTDT and in GI leave collection running and Browse complete.
Not in scope here: the release catalogue bundles only OPC UA; IEC 104 joins it in WANT 2a4.
