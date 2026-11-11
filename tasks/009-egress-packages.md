# 009 — Egress as installed packages: Kafka first, Kokonoe MQTT/Sparkplug on the same contract
Status: BRIEF

## Brief
Goal: WANT.md Next #2a3. Every egress is an installed package reading sealed records through the 1c
port, one position per destination, secrets as references; Kafka is the first new one and Kokonoe's
MQTT JSON/Sparkplug move onto the same contract. SOLID: new egress = new package, zero engine edits.
Decided 2026-11-11: Kafka uses rust-rdkafka (bundled librdkafka, BSD-2), inside the Kafka package only.
Change:
1. Contract `sink-v1` in a new kyubi-core module beside source-v3/v4: manifest resource + small
   capability set, Setup/Validate, credential refs as source-v4. Host sends ordered bounded batches of
   sealed envelopes plus neutral mapping rows; package answers "delivered through seq N" only after the
   destination confirmed. Batch size, in-flight window, ack timeout, retry come from the package
   manifest within host policy defaults in a config TOML (like installed_sources DEFAULTS) — no constants.
2. New crate `kyubi-sink-process` mirroring kyubi-source-process: host implements core `Sink` over
   `LogReplaySource`; package side `server::serve`; shared egress conformance suite. A neutral position
   store (trait) with one atomic file per destination, advanced only by acks; restart resumes after it
   (republish, never skip). A down destination blocks neither ingest nor other destinations.
3. Destinations configured like installed connections (package id/version/digest, settings, secret refs)
   via the existing review/apply/reload path; `kyubi kokonoe run --replica` runs the same packages.
   kyubi-bin is only the composition root: injects read source, resolver, position store, package repo.
4. `crates/kyubi-kafka` (bin `kyubi-kafka-adapter`; `connectors/native-kafka/{package.ps1,rating.toml,
   README.md}`): brokers, topic, TLS, SASL PLAIN/SCRAM (password by reference), idempotence on, acks=all,
   key = channel identity (order per key). Ack N only when all messages <= N are broker-acknowledged.
5. MQTT JSON and Sparkplug become installed egress package(s) on `sink-v1`. Move every MQTT/Sparkplug
   type out of shared code into them: kyubi-core kokonoe_sparkplug/topic/transport/payload and the
   MQTT port in ports.rs; kyubi-bin kokonoe_config and face code in run_kokonoe, run_reload, run,
   replica, operations, ops_metrics, adapter_settings. Births, compacted view, bdSeq, will, clears live
   in the package data folder. Dev phase: old position/config files may be dropped; no compat code.
6. adapter_agnostic discovers shared crates from the workspace (every member not marked as a package
   crate in its Cargo.toml metadata) instead of a hardcoded list. Mark protocol crates (connectors,
   opcua-common, opcua-write, iec104, fins, kafka, mqtt package/s) as package crates. kyubi-gateway and
   kyubi-command get a visible `pending = "WANT #4"` marker the guard prints (decided 2026-11-11; #4
   removes it; no gateway/write migration here). Neutralise the other hits: kyubi-tui OPC UA labels and
   fake ids (use the manifest's display name), the kyubi-ingest-json comment, the kyubi-mapping-xlsx test.
7. Tests: shared suite passed unchanged by Kafka, MQTT, Sparkplug and a fake package (no ack before the
   destination confirms; restart loses no seq; per-key order; independent positions; down destination
   doesn't stop ingest; no secret in state files/logs; fake package installs with zero engine edits).
   Kafka on rdkafka MockCluster (error then recovery); MQTT/Sparkplug on a fake transport, WAL and replica.
Don't: commands into Kokonoe, command.rs, gateway write migration (#4), WAL format/seal order, cloud/S3 (#5), Kafka consumer,
web UI (#7; the kyubi-tui neutralising in step 6 is in scope), default catalogue (2a4), GPL. Add no checks not listed. Don't stop at a partial slice.
Build: CMake ships in VS 2022 BuildTools (Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin), not on
PATH; add it for the build only.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-sink-process -p kyubi-kafka -p kyubi-mqtt -p kyubi-config -p kyubi-core -p kyubi-bin`
- `cargo test -p kyubi-core --test adapter_agnostic` (no crate list in the test)
- `cargo tree -p kyubi-bin -e normal | grep -i -E "rdkafka|kyubi-mqtt"` empty
- `git grep -n -i -E "kafka|sparkplug|mqtt" -- crates/kyubi-core/src crates/kyubi-bin/src crates/kyubi-sink-process/src ':!crates/kyubi-core/src/command.rs'` empty

## Result
Commit: None; no implementation edits or checks run. Read-only dependency and boundary inventory completed on main at 1db862b; user-owned tools/local-demo.ps1 preserved.
Evidence: Existing guard excludes gateway/config/UI via its fixed crate list. Brief #6 removes that list, so existing gateway coupling becomes newly in scope: kyubi-gateway/Cargo.toml:18-20, src/runtime.rs:449 constructs the protocol write driver, src/observation.rs:73 selects a protocol origin.
Evidence: The same expanded scan reaches kyubi-tui/src/workspace.rs:180 and src/workspace_render.rs:234, which still implement a protocol-specific connection preview, plus vendor-named test fixtures. These are shared UI code, not installed package implementations.
Conflict: Passing the expanded guard requires addressing or explicitly classifying these legacy areas, while this task excludes command/UI work and WANT #4 defers gateway neutralization. Marking shared code as an installed package merely to avoid scanning would conceal the boundary violation.
Decision needed: explicitly define the legacy composition/UI scope for the metadata-based guard, or authorize their neutralization and corresponding focused gates in this task. Requested owner decision before implementation; no silent exception, partial feature, commit or push.

## Review
