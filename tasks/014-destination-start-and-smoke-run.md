# 014 — Destinations start on any path; one owned smoke run for every package
Status: BUILT

## Brief
Goal: owner decision 2026-11-12 (CHANGELOG.md): every installed package is proven by one command
against a simulator, and a destination never fails to start silently (found: Kafka never starts
when the state path is deep; `state/kokonoe/packages/<64 hex>/<64 hex>` passes 260 chars).
013 is parked at REDO: do not read, change or stage context/bench, context/naming or its files.
Change:
1. Destination start-up (crates/kyubi-sink-process `Host::spawn`, kyubi-bin `run_kokonoe.rs`):
   package data folders use a short fixed-length prefix of each fingerprint (length from a config
   TOML, never a literal); a collision is a clear error. Apply the same rule wherever source
   packages nest full fingerprints. Dev phase: positions may reset; no compatibility code.
2. Never drop the cause: every `map_err(|_| Error::Io)`-style loss on the open / spawn / deliver
   path carries the OS error and the path into `status` and the run output as one plain line (no
   secrets). A destination that cannot start shows "down: <cause>"; an unreachable broker, a
   rejected login or a missing topic shows the destination's own reason instead of "connecting" forever.
3. `connections test` / `apply` for a destination either really opens it, or says "settings
   valid, not connected". Never "Validated" for something it did not reach.
4. `tools/smoke/run.py` (Python stdlib + tools/batch-demo/requirements.txt): finds its cases in
   `connectors/*/smoke.toml` (data; the runner names no adapter): manifest command, simulator
   command and ready line, settings, channels, minimum values. Per case, in fresh temp folders
   at a short and a deep (> 200 chars) state path: review, install, run, values in `read`, kill,
   `verify` OK, rerun resumes with one downtime gap per channel. Destinations also: messages
   consumed, contiguous, no duplicates after the kill. One PASS / FAIL / SKIP(reason) line per
   case and path; exit 1 on any FAIL. It removes only what it started.
5. Cases: OPC UA (tools/batch-demo/simulator.py); IEC 104 and FINS (make each crate's test server
   runnable as a dev-only fixture, never shipped); PLC4X Modbus TCP (plain-socket simulator; SKIP
   when Java or the jar is missing); Kafka, MQTT JSON and Sparkplug (docker brokers on private
   loopback ports; SKIP when KYUBI_SKIP_DOCKER_TESTS=1 or docker is absent).
6. One shared helper writes the current `[edge]` / `[context]` / `[naming]` config; the stale
   writers use it or go: tools/batch-demo/prepare.py, tools/command-demo/prepare.py,
   connectors/java-plc4x/tests/rehearsal.py.
Don't: outage / gap logging, new protocols or drivers, tools/local-demo.ps1, data/, the WAL
format, error wording beyond step 2. No partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; clippy -D warnings on touched crates
- `cargo test -p kyubi-sink-process -p kyubi-source-process -p kyubi-bin -p kyubi-kafka -p kyubi-mqtt`
  including a new test that starts a destination under a state path longer than 260 chars
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `python tools/smoke/run.py`: no FAIL; every SKIP states its reason. With docker and
  KYUBI_SKIP_DOCKER_TESTS unset, Kafka and MQTT are PASS at the deep path
- a test asserts tools/smoke/run.py contains no adapter or protocol name

## Result
Commit: `task-014-r1` (this task commit; preserves upstream merge `706a51c`).
Changed: Broker image preparation precedes readiness; fixtures report failures and use reachable internal/external listeners; connections/runtime profiles use reviewed CLI apply.
Changed: Preserve reviewed executable spelling; explicit `{artifact_absolute}` runtime argument supports ordinary Windows artifact paths without changing `{artifact}` behavior.
Changed: Restart waits for readings beyond the new worker epoch, then checks one downtime gap/channel; JSON retained refreshes explicitly allow only identical payloads.
Check output: fmt and touched-crate all-targets Clippy `-D warnings` PASS; required five-crate suites plus process PASS (431 tests, ignored tests not run).
Check output: Installed-source config (6), adapter-agnostic guard (1), Python runner contracts (9) PASS.
Check output: Full Windows smoke with Java 21 and Docker: 14 PASS, 0 SKIP, 0 FAIL, including short/deep delivery, kill/verify/restart and independent consumers; owned containers removed, Docker stopped.
Status evidence: missing topic: `down: RD_KAFKA_RESP_ERR_UNKNOWN_TOPIC_OR_PART`; wrong password: ``down: 127.0.0.1:62718: Connection refused, return code: `NotAuthorized` ``.
Problems: Linux/macOS and production TLS/SASL brokers not exercised; fixture evidence: `%TEMP%/kyubi-014-r1-smoke.log` and owned `kyubi-smoke-*` folders.

## Review
Verdict: REDO (r1, 2026-11-12). Good: fmt, clippy --workspace, 576 tests, adapter_agnostic pass;
runner names no adapter; OPC UA, IEC 104, FINS PASS at both paths; with Docker, MQTT JSON and
Sparkplug DID deliver under a 303-char state path, so the start-up fix works. But the cases you
could not run fail when run (Docker 28.1.1, JRE on PATH), twice:
1. kafka short+deep "deadline elapsed": smoke_broker.py never prints READY (its log is empty,
   Kyubi never starts). Make it pass; pull the image outside the ready deadline and print why.
2. mqtt-json / mqtt-sparkplug: "expected one downtime gap per channel, got {}" - run 2 is stopped
   with only Started/Opened sealed. Also mqtt-json/short once: "duplicate consumed sequence across
   restart" (JSON re-sends retained latest values on reconnect): fix it or declare it in the case.
3. plc4x-modbus with Java: "kyubi: Required runtime profile is unavailable". The case must apply
   its runtime the reviewed way. 4. Show step 2 in Result: exact `status` text for a wrong
   password and a missing topic. Run the smoke yourself with Docker and Java: build first, start
   Docker only for the run (16 GB machine). Evidence: %TEMP%\kyubi-smoke-* from 11:42 and later.
