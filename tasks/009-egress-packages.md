# 009 — Egress as installed packages: Kafka first, Kokonoe MQTT/Sparkplug on the same contract
Status: DONE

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
Commit: task-009-egress-packages-r1 (tag on this commit; addresses the REDO review below).
Changed: Kafka synchronously enqueues at most the manifest in-flight window, retires delivery reports in order, and acknowledges the batch only after every report succeeds.
Changed: destination checkpoints no longer include the package pin; package-owned state remains version/digest-isolated.
Related fix: the upgrade test exposed shutdown cancelling a pending pipe exchange before Close; shutdown now completes that exchange under its existing deadline, or ends the failed session without reusing it.
Evidence: MockCluster observes exactly 1 and 3 outstanding messages under the respective budgets while down, then confirms all 6 after recovery; installed fake v1 delivers 1-4, v2 resumes at 5-6, and a deliberately blocked maintenance exchange closes correctly.
Check: cargo fmt --check and workspace/all-target Clippy -D warnings PASS; listed six-package tests PASS (795 passed; 2 existing soak tests ignored, never run).
Check: explicit core adapter_agnostic PASS; required normal dependency tree and shared-source git grep empty.
Limits: pre-fix pin-scoped checkpoints are not migrated (development-only format change allowed by Brief); real TLS/SASL brokers and Linux/Pi remain unverified.
Preserved: user-owned tools/local-demo.ps1, data, WALs and credentials untouched; no new dependencies or compatibility shim.

## Review
Verdict: REDO
Checks re-run by reviewer: fmt, clippy, six-package tests, guard, cargo tree, git grep all PASS.
Fixes:
1. Kafka ignores the manifest in-flight window: `deliver` awaits each send before the next, so one
   broker round-trip per record. Enqueue up to `policy.in_flight` sends, then await them in order
   (idempotence keeps per-key order); ack N only after all <= N confirmed. Add a MockCluster test that
   more than one send is outstanding.
2. Positions are not one per destination: `run_kokonoe::namespace` keys the position directory by
   package version + digest, so a package upgrade resets progress and republishes the whole log.
   Key positions by destination id only (package data folder may stay digest-keyed). Test: upgrade
   the fake package, restart, delivery resumes after the saved seq.

## Review (r1)
Verdict: DONE
Reviewer re-ran all Check commands: fmt, clippy, six-package tests (795 passed, 2 soak ignored),
guard, cargo tree, git grep all PASS. Both fixes verified: Kafka admits exactly the manifest
in-flight window (MockCluster 1 and 3), positions keyed by destination only (fake v1 -> v2
resumes at 5). Shutdown race fix accepted.
Note: the r1 code landed in b84bf82 under a WANT commit message, because the reviewer committed
WANT.md while the r1 work was staged. History left as pushed; tag task-009-egress-packages-r1 is correct.
Limits carried: real TLS/SASL brokers and Linux/Pi unverified.
