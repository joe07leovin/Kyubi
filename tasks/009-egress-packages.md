# 009 — Egress as installed packages: Kafka first, Kokonoe MQTT/Sparkplug on the same contract
Status: BRIEF

## Brief
Goal: WANT.md Next #2a3. Every egress is an installed package reading sealed records through the 1c
port, with one position per destination and secrets as references; Kafka is the first new one and
Kokonoe's MQTT JSON/Sparkplug faces move onto the same contract. Decided 2026-11-11: Kafka uses
rust-rdkafka (bundled librdkafka, BSD-2), inside the Kafka package only.
Change:
1. Contract `sink-v1` in a new kyubi-core module beside source-v3/v4 (manifest resource + delivery
   capability, Setup/Validate, credential refs as source-v4). Host sends ordered bounded batches of
   sealed envelopes plus neutral mapping rows; package answers "delivered through seq N" only after the
   destination confirmed. No protocol named.
2. New crate `kyubi-sink-process` mirroring kyubi-source-process: host implements core `Sink` over
   `LogReplaySource`; package side `server::serve`; a shared egress conformance suite. One atomic position
   file per destination (move kyubi-mqtt's PositionFile somewhere neutral), advanced only by package acks;
   restart resumes after it (republish, never skip). A down destination blocks neither ingest nor others.
3. Destinations configured like installed connections (package id/version/digest, settings, secret refs)
   through the existing review/apply/reload path; `kyubi kokonoe run --replica` runs the same packages.
4. `crates/kyubi-kafka` (bin `kyubi-kafka-adapter`; `connectors/native-kafka/{package.ps1,rating.toml,
   README.md}`): brokers, topic, TLS (CA/client cert), SASL PLAIN/SCRAM (password by reference),
   idempotence on, acks=all, key = channel identity (order per key). Ack N only when all messages ≤ N
   are broker-acknowledged; an error advances nothing.
5. MQTT JSON and Sparkplug become installed egress package(s) on `sink-v1`; births, compacted view,
   bdSeq, will and clears live in the package's data folder. Delete the compiled-in faces from kyubi-bin.
   Dev phase: old position files may be dropped; no compat code.
6. Tests (shared suite, passed unchanged by Kafka, MQTT, Sparkplug and a fake package): no ack before the
   destination confirms (dies mid-batch => position not past it); restart loses no seq; per-key order;
   independent positions for two destinations; down destination does not stop ingest; no secret in state
   files or logs; fake package installs with zero engine edits. Kafka on rdkafka MockCluster (idempotent,
   broker error then recovery); MQTT/Sparkplug on the existing fake transport, from WAL and replica.
Don't: WAL format/seal order, cloud link or S3 (#5), commands into Kokonoe (#4), Kafka consumer, UI,
default catalogue (2a4), GPL code. Add no checks not listed. Don't stop at a partial slice.
Build: CMake ships in VS 2022 BuildTools (`...\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\
CMake\bin`), not on PATH; add it for the build only.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-sink-process -p kyubi-kafka -p kyubi-mqtt -p kyubi-config -p kyubi-bin`
- `cargo test -p kyubi-core --test adapter_agnostic`, with kyubi-sink-process added to its crate list
- `cargo tree -p kyubi-bin -e normal | grep -i -E "rdkafka|kyubi-mqtt"` empty
- `git grep -n -i -E "kafka|sparkplug|mqtt" -- crates/kyubi-sink-process/src <new sink-v1 module>` empty

## Result

## Review
