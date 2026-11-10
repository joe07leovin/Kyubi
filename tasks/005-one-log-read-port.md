# 005 — Kokonoe publishes from the local WAL or a verified replica through one port
Status: DONE

## Brief
Goal: WANT.md Next #1c. The same Kokonoe code publishes from the live local WAL or from a verified
imported replica (sealed segments + acknowledged head). Local only; no cloud service.
Today the faces in kyubi-mqtt already read through `kyubi_core::LogReplay`, but
crates/kyubi-bin/src/run_kokonoe.rs binds them to `kyubi_wal::WalReader` (lines 48, 66, 716).

Change:
1. run_kokonoe.rs takes the read port (`LogReplay`, or one small trait next to it in
   kyubi-core/src/ports.rs if a shared/cloneable handle is needed), never a WAL type. Only the
   composition root picks the implementation.
2. Replica read: open a replica directory written by `WalWriter<Importing>` with the existing
   verify-on-open detached reader; serve only up to its ACKED head. A tampered segment, a fork or a
   missing ACKED refuses to start (no repair, no fallback to a partial read).
3. Make a replica locally: `kyubi replica import --from <wal dir> --to <replica dir>` copies sealed
   envelopes up to the source's acknowledged head through `LogImport` (re-runs are no-ops; a fork
   is refused and alarmed, as the import writer already does).
4. Publish from it: `kyubi kokonoe run --replica <dir>` starts only the Kokonoe faces from the
   config: no sources, no ingest, no writes, no gateway. Its publish positions are stored apart
   from the plant's positions, so the two never move each other's position.
5. Tests: (a) one test runs the JSON and Sparkplug faces against a fake transport, once from a live
   WAL and once from a replica of it, and asserts identical published messages; (b) records past
   the replica's ACKED head are not published; (c) a tampered replica refuses to start.

Don't: change the WAL format, seal/ACKED order or the import rules; put the live WAL or the replica
on object storage or network shares; build a link, cloud upload, rules engine or credentials
(WANT #2); touch the UI. Add no checks this Brief does not list. Don't stop at a partial slice.

Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-core -p kyubi-wal -p kyubi-mqtt -p kyubi-bin`
- `cargo test -p kyubi-core --test adapter_agnostic`
- `git grep -n "kyubi_wal" crates/kyubi-bin/src/run_kokonoe.rs` is empty
- Manual: import a replica from a small local WAL, run `kyubi kokonoe run --replica` against a
  local broker or the test transport, then `kyubi verify` on the source WAL still passes.

## Result
Commit: `task-005-one-log-read-port` (stable Git tag for this single task commit).
Changed: LogReplaySource/boxed LogReplay; both face launchers use only the read port; live callers retain their existing readers.
Changed: verified, complete import-mode replica open (ACKED required, no repair); bounded local LogImport CLI with idempotence/fork alarms.
Changed: standalone Kokonoe CLI only; isolated replica positions, file lock and MQTT session IDs; no source, ingest or gateway startup.
Checks: cargo fmt --check PASS; cargo clippy --workspace --all-targets -- -D warnings PASS.
Checks: four-crate cargo test PASS (903 passed, 2 ignored/not run); adapter_agnostic PASS (1); launcher WAL grep empty.
Evidence: both faces byte-identical live/replica; source/replica ACKED fences; duplicate import, fork alarm, missing ACKED, tamper/incomplete-tail refusal without repair and position isolation tests PASS.
Manual: disposable native CLI import 3 / repeat 0; loopback MQTT broker received value/evidence seq 3; plant positions absent; source kyubi verify PASS (3 records). Logs: TEMP/kyubi-005-{tests,clippy,guard,fmt}.log.
Problems: tool console did not deliver Ctrl+C to disposable CLI publishers; cleaned up those processes explicitly. Cancellation/drain/offline ACK paths pass in transport tests. No cross-platform gate requested/run.

## Review
Review of 9dd1b7f (tag task-005-one-log-read-port):
Verdict: DONE
fmt, workspace clippy -D warnings, four-crate tests (904 passed, 2 ignored), guard test pass;
run_kokonoe.rs has no kyubi_wal. New port is one small trait (LogReplaySource) beside LogReplay;
WAL format, seal/ACKED order and import rules unchanged. Replica open requires import mode,
ACKED and no torn tail, and repairs nothing. Tests cover identical JSON+Sparkplug output
live vs replica, ACKED fence, damaged/missing-ACKED refusal, fork alarm. Manual run accepted
from Result (not repeated here).
