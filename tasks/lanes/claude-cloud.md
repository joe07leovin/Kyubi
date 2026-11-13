# Lane: Claude cloud
Branch: `lane/claude-cloud-batch-1`

## Batch 1 — messaging out and in (WANT 2a3b and "Ships with")
Status: BUILT
1-2 are destinations on the sink contract: sent only after the server's own confirmation
(JetStream ack; AMQP publisher confirm), per-key order kept.
3-5 are sources on the source contract for devices and systems that already publish: every
message is kept with its bytes and its own time where it carries one; a lost connection or a
missed sequence is reported as loss; nothing is acknowledged to the far side before it is sealed.
Shared crate allowed: none expected. Built: `kyubi-mqtt-subscribe` (MQTT 3.1.1 subscription
session, loopback broker fixture, fixture publisher and the source-v4 session, used by 3 and 4). Do not edit the existing kyubi-mqtt or kyubi-kafka crates.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | NATS JetStream out | `native-nats` | `nats`, exact tag |
| 2 | RabbitMQ out (AMQP 0-9-1) | `native-rabbitmq` | `rabbitmq`, exact tag |
| 3 | MQTT subscribe in (3.1.1) | `native-mqtt-in` | `eclipse-mosquitto:2.0.22` |
| 4 | Sparkplug B subscribe in (births, deaths, sequence gaps as loss) | `native-sparkplug-in` | `eclipse-mosquitto:2.0.22` |
| 5 | Kafka consume in | `native-kafka-in` | `docker.redpanda.com/redpandadata/redpanda:v24.3.18` |

## Result
1. native-nats: BUILT. Hand-written NATS client; sent only after the JetStream PubAck; one
   unconfirmed message at a time (`in_flight = 1`) so a refusal can never let a later message of
   the same key be stored first; `Nats-Msg-Id` = log:seq deduplicates replays inside the stream's
   duplicate window (2 min default; older replays are byte-identical copies); log and key as
   headers; peer version from INFO, minimum 2.2.0; plaintext only (TLS-required servers refused).
   fmt/clippy clean; tests 7 + 3 (shared contract, undeclared shape, old version refused); loopback
   smoke PASS short/deep. Docker case `native-nats-server` (`nats:2.10.22 -js`, missing-stream check).
2. native-rabbitmq: BUILT. Hand-written AMQP 0-9-1 publisher; confirm-mode channel, persistent,
   mandatory; a batch counts only when every publish is acked; nack, NO_ROUTE return or server close
   fails it with the server's reason; `in_flight = 1` for per-key order (same reason as 1); login
   SASL PLAIN (references) or ANONYMOUS; peer version from server properties, minimum 3.8.0;
   plaintext only. fmt/clippy clean; tests 4 + 12; loopback smoke PASS short/deep. Docker case
   `native-rabbitmq-broker` (`rabbitmq:4.1.0`, anonymous login via mounted conf, missing-exchange and
   wrong-password checks); ANONYMOUS support in 4.x was confirmed only from secondary sources.
3. native-mqtt-in: BUILT. Channel = exact topic (bytes/utf8/json); exact bytes kept, a value not
   fitting its encoding kept as `bytes`, retained replays status 1; QoS 0 with manual acks, so
   nothing is ever acknowledged (tested against a broker that sends QoS 1); loss on disconnect;
   wrong credentials stop as authentication failure. fmt/clippy clean; tests 3 (+2 in the shared
   crate); shared suite ~200 values/s (declared 100); loopback smoke PASS short/deep. Docker case
   `mqtt-in-mosquitto` (`eclipse-mosquitto:2.0.22`; the broker stops itself when the fixture
   publisher goes silent so the outage step is a real disconnect).
4. native-sparkplug-in: BUILT. Non-primary host application: channel = `group/edge/device/metric`;
   births name aliases and types; NDEATH/DDEATH (matching bdSeq) = disconnected loss; broken `seq`
   or unnamed aliases = overflow gaps for that node; data sets/templates/arrays = encode-failure
   gaps; nulls kept empty and bad; Quality property mapped. Never publishes STATE, rebirth or
   commands. Reuses kyubi-mqtt's Sparkplug protobuf types. fmt/clippy clean; tests 7; shared suite
   ~300 values/s (declared 100); loopback smoke PASS short/deep. Docker case
   `sparkplug-in-mosquitto` (same broker script as 3).
5. native-kafka-in: BUILT. Hand-written plaintext reader (Metadata v4, ListOffsets v1, Fetch v4,
   record batch v2, CRC-32C); never joins a group or commits; starts at the latest offset per Open;
   value bytes and record time kept; tombstone empty with status 1; keys and headers NOT kept;
   offset holes/retention = overflow gaps; compressed batches (no codec) and values over 64 KiB =
   encode-failure gaps; missing topic refused, never created. fmt/clippy clean; tests 8; shared
   suite ~100 values/s (declared 50); loopback smoke PASS short/deep. Docker case
   `kafka-in-redpanda` (`redpanda:v24.3.18`, TCP relay so the outage is a real disconnect).
Contract gaps for the main lane: (a) a source gets no "sealed" confirmation, so 3-5 can never
acknowledge or commit; QoS 1/2 MQTT and committed Kafka offsets need one. (b) A per-channel
disconnected gap (Sparkplug node death) is widened by the host to every channel of the source.
(c) A source refusal is a fixed code: the operator cannot be told which topic is missing.
(d) A source package is not told the host's payload limit (Kafka copies the 65536 default).
Review fixes (after the 2026-11-13 review):
1. MQTT in rate: a read now also takes the messages already arrived (up to its capacity), so the
   rate no longer depends on one pipe round trip per message; declared 60 values/s, loopback
   measures ~200 (Sparkplug in shares the code: ~300 for 100 declared).
2. RabbitMQ real broker: the fixture mounted the repository's config file, which a Windows
   checkout can turn into CRLF; RabbitMQ refuses that and the container stopped. It now mounts an
   LF-only copy from the run folder, and prints the broker log and fails at once if the broker
   stops by itself. Not re-run here (no Docker); ANONYMOUS still unconfirmed on a real 4.x broker.
3. Kafka in: keeps a read position per topic partition (shared crate kyubi-source-position),
   saved only when the next Read arrives, replayed after a restart: may repeat after a crash,
   never skips; out-of-range offsets are overflow gaps; `start` = earliest (default) / latest
   without a stored position; `payload` = record (default: JSON with topic, partition, offset,
   time, key, value, headers) or value. Tests 12, loopback smoke PASS short/deep; Redpanda case
   not re-run here. Positions are not tied to a cluster identity.
Could not run here: every Docker smoke case (no Docker in this sandbox). The smoke runs needed
`USER` set (sandbox has none). `--build-only` across the whole repo fails here on kyubi-kafka's
rdkafka build (missing curl headers), unrelated to this batch; each case was built with `--case`.

## Batch 2 — more out, and the batch 1 brokers in (owner decision 2026-11-13: keep going)
Status: BUILT
Branch: `lane/claude-cloud-batch-2`, made from the batch 1 branch so its code can be reused;
its own pull request. Same rules as batch 1.
1-3 are destinations on the sink contract; 4-5 are sources on the source contract.
Shared crate allowed: one per broker family if the in and out packages of NATS or of RabbitMQ
share code (connection, credentials); never a second copy (rules.md 11).
Built: `kyubi-nats-common` (NATS wire, client/login, simulator loop; used by native-nats and
native-nats-in), `kyubi-amqp-common` (AMQP codec, connection/login, simulator core; used by
native-rabbitmq and native-rabbitmq-in), `kyubi-source-position` (durable package-local read
position for consuming sources; used by native-nats-in, meant for Kafka/SQL/CSV in too).

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | MongoDB out (one document per sealed record, key = log identity and position) | `native-mongodb` | `mongo`, exact tag |
| 2 | CSV file out (append, a row counts as sent after it is flushed to disk) | `native-csv-out` | none; a temp folder |
| 3 | OpenTelemetry out (OTLP over HTTP, sent only on a 2xx reply) | `native-otlp` | none; loopback only |
| 4 | NATS JetStream consume in | `native-nats-in` | the batch 1 `nats` image |
| 5 | RabbitMQ consume in (AMQP 0-9-1, ack to the broker only after sealing) | `native-rabbitmq-in` | the batch 1 `rabbitmq` image |

## Batch 2 Result
1. native-mongodb: BUILT. Hand-written MongoDB client (isMaster handshake, OP_MSG, BSON subset,
   SCRAM-SHA-256 on sha2); one document per sealed record `{_id: "<log>:<seq>", log, seq, key,
   kind, evidence}`; sent only after an ordered insert reply with ok, n = all documents and no
   writeConcernError (w majority or 1, journaled); a duplicate _id counts as stored only after
   reading back an identical document; one insert in flight and ordered inserts stop at the first
   refusal, so per-key order holds; peer version from buildInfo, minimum 3.6.0; plaintext, single
   endpoint. fmt/clippy clean; tests 10 + 3 (shared contract, undeclared shape, 3.4.24 refused);
   loopback smoke PASS short/deep (`duplicates = "reject"`). Docker case `native-mongodb-server`
   (`mongo:7.0.14`, wrong-login check).
2. native-csv-out: BUILT. One append-only file per log in a chosen folder, one row per sealed
   record (sequence, log, key, kind, base64 evidence); a batch counts only after it is flushed to
   disk; on open the last complete row says what is on disk, so a replay writes no row twice, and a
   torn last row is cut off. fmt/clippy clean; tests 3 (shared contract with the folder moved away
   as the outage, refusals, replay/torn row); loopback smoke PASS short/deep (independent file
   reader, missing-folder failure check). No container case (local folder).
3. native-otlp: BUILT. OTLP/HTTP logs, JSON encoding only; a record counts only on an HTTP 2xx with
   no rejected records (partial success = not sent; 429/502/503/504 = busy, retried); one record
   per request, one request at a time, so per-key order holds; optional header token by reference
   (https or loopback only); receiver version not announced. fmt/clippy clean; tests 8 + 3;
   loopback smoke PASS short/deep (404 failure check). No container case (loopback only).
4. native-nats-in: BUILT. One ephemeral pull consumer per session with ack_policy none: nothing is
   ever acknowledged. Channel = exact stream subject (bytes/utf8/json; a value not fitting kept as
   bytes), data with the stream's stored time. Position = last stream sequence handed to the host,
   stored only when the host asks for the next Read; a restart replays from it: may repeat after a
   crash, never skips. Disconnect = loss; messages removed before reading = overflow on every
   selected subject (the server cannot say which); values over 64 KiB = encode-failure gap; missing
   stream refused. Peer version from INFO, minimum 2.10.0 (several filter subjects). fmt/clippy
   clean; tests 1 + 1 + 7 (shared suite ~195 values/s, declared 100); loopback smoke PASS
   short/deep. Docker case `nats-in-server` (`nats:2.10.22 -js`, TCP relay so the outage is a real
   disconnect).
5. native-rabbitmq-in: BUILT. Channel = an existing queue (passive declare; missing = configuration
   error). Deliveries are acknowledged (basic.ack multiple) only when the host asks for the next
   Read, and only on the connection that gave them; the broker holds the position and redelivers
   the rest: may repeat after a crash, never skips; redeliveries status 1; timestamp property as
   source time. PLAIN or ANONYMOUS, minimum 3.8.0, plaintext. fmt/clippy clean; tests 1 + 5 (+4 in
   kyubi-amqp-common); loopback smoke PASS short/deep. Docker case `rabbitmq-in-broker`
   (`rabbitmq:4.1.0`, batch 1 conf, TCP relay outage).
The batch 1 sinks native-nats and native-rabbitmq now use the shared crates; their tests are
unchanged and pass, and their loopback smoke cases were run again: PASS short/deep.
Contract gaps for the main lane: (a) no sealed-through acknowledgement for sources: 4 and 5 move
position / acknowledge when the next Read arrives, i.e. after hand-over to the host, not after
sealing; a host crash after the next Read but before the previous batch is sealed loses that
batch for both (4 has saved its position past it, 5 has acked it). A sealed-through
acknowledgement in the source contract closes this. (b) WireSample has
no field for a message identity (stream/sequence, message-id): repeats are byte-identical but not
marked, except RabbitMQ's redelivered flag. (c) The smoke harness reads `duplicates` only for
destination feeds, so the sources' smoke.toml state "may repeat after a crash, never skips" as a
comment. (d) The sink error has no retryable-versus-permanent kind (OTLP busy vs refused differ
only in text). (e) An outage that a consuming source later replays is still recorded as a
disconnected gap. (f) Batch 1 native-kafka-in now follows the consume rule too (batch 1 review fix 3).
Review fixes (after the 2026-11-13 review):
1. RabbitMQ real-broker cases: same cause and fix as batch 1 fix 2 (LF-only config copy, broker
   log on early stop), applied to the RabbitMQ in fixture too; native-rabbitmq-broker gets it
   through batch 1. Not re-run here (no Docker). This branch is rebuilt on the fixed batch 1, so
   it also carries the MQTT in rate and Kafka in position fixes.
2. Shovel: the AMQP codec keeps the exact header table and decodes past unknown header types;
   RabbitMQ in gains `payload = value|record` (record = fixed-order JSON with queue, message_id,
   timestamp, exact headers and body in base64), so a shovel repeat (a new, unflagged delivery)
   is recognisable by queue + message_id and byte-identical unless re-stamped with another
   `x-shovelled-timestamp`. One shared fixture (`connectors/native-rabbitmq/smoke_shovel.py`) runs
   two `rabbitmq:4.1.0` brokers, the Shovel plugin on the plant, an on-confirm dynamic shovel and
   a real link cut, for new cases `native-rabbitmq-shovel` (counted at the hub, identical-evidence
   repeats) and `rabbitmq-in-shovel` (reads the shovel-filled hub queue). Both tutorials have a
   "Through a shovel" section. Tests 25 (codec, sink suite, source suite + shovel-header and
   repeat tests); loopback smoke PASS. Shovel cases not run (no Docker); shovel parameters read
   from the rabbitmq-website and rabbitmq-server v4.1.0 sources on GitHub.
3. NATS leaf nodes: both NATS adapters gain an optional JetStream `domain` setting (empty =
   unchanged); prefix, simulator routing and PubAck domain check live once in
   kyubi-nats-common::domain. NATS in sends every API call under `$JS.<domain>.API.` and keeps one
   position per domain; NATS out counts a message only when the PubAck names the domain. New cases
   `native-nats-leaf` and `nats-in-leaf` (nats:2.10.22 hub and leaf, accounts as in the NATS
   leaf-node docs read from the nats.docs repository) share one fixture whose relay is the only
   leaf-hub link, so the cut is real. Each NATS tutorial gains "On a leaf node". Tests pass;
   loopback smoke PASS; leaf cases not run (no Docker). A host firewall may block the
   container-to-relay path; the out case cuts the link itself (the harness outage is source-only).
Coupling audit fixes (messaging-and-business.md, coupling audit 2026-11-13, items 5-8):
4. Item 5, output names as data: new shared crate kyubi-sink-layout loads a layout file
   (`[[output]] name = ..., field = log|sequence|key|kind|evidence|source_time|observed_time`),
   the same idea as the database lane's table layout. It refuses, with the cause, a name used
   twice, a field named twice, an unknown field or key, a field the destination cannot write and
   a layout that drops what the destination needs (OTLP: sequence; MongoDB: sequence and
   evidence; CSV: sequence, log and evidence), plus each protocol's name rule (NATS: no `Nats-`,
   `:` or space; AMQP: no `x-`; MongoDB: no `_id`, `$` or dot; CSV: no comma or quote; OTLP: not
   `service.name`). Each of the five sinks ships `connectors/<name>/layout.toml` equal to its
   previous names and takes a site's file from the new optional `layout` setup field (absolute
   path; empty = shipped). Simulators and smoke consumers read the shipped names from the same
   file (the CSV simulator also takes a layout path); the OTLP scope name moved to policy.toml.
   CSV refuses a file whose header is another layout's. No output name in Rust outside tests and
   the shipped files (receipt keys and smoke stream/queue names are fixture formats). Each sink
   gains a renamed-layout test; the shared delivery suites are unchanged and pass. Each tutorial
   has "Names the receiver sees".
5. Item 6, one message key: the key derivation (reading -> channel id, gap -> channel, else the
   log id) is `kyubi_sink_layout::key`, used by all five sinks; the five copies are gone, and the
   record times (reading: device and observed time, gap: detection time) are
   `kyubi_sink_layout::times`, used by OTLP and by the layouts' time fields. Property tests cover
   readings and gaps. Main's kyubi-kafka (crates/kyubi-kafka/src/lib.rs, the record key) still
   has the sixth copy: this lane may not edit it; the main lane should depend on
   kyubi-sink-layout and call `key` (and could take a layout for its `kyubi-log` header too).
6. Item 7, two Kafka stacks: kept, on purpose, for now; no code change. Why: (a) the consumer
   needs only Metadata v4, ListOffsets v1 and Fetch v4 with record batch v2, read-only, with no
   group and no offset commit, and positions in Kyubi's own position store; the hand-written
   subset is about 950 lines and its loopback simulator uses the same codec, so the shared
   source suite and the smoke case run with no broker and no C toolchain. (b) Main's destination
   needs what is large to hand-write and well done by librdkafka: the idempotent producer
   (enable.idempotence, acks=all, InitProducerId and sequence numbers), TLS and SASL. (c) rdkafka
   (librdkafka, BSD-2) builds C with cmake and vendored OpenSSL; it does not build in this
   sandbox (missing curl headers), so a consumer on it could not be tested here, and its
   simulator would have to speak librdkafka's negotiated API versions (ApiVersions, newer
   Fetch). (d) This lane may not edit kyubi-kafka. Cost of two stacks: Kafka protocol fixes in
   two places, and the consumer still lacks TLS, SASL and compressed batches, which rdkafka has.
   Follow-up for the main lane, pick one: either move native-kafka-in onto rdkafka (assign with
   explicit offsets, enable.auto.commit=false, never commit, watermarks for retention gaps) and
   give up the in-repo simulator for a container case, or move native-kafka-in/src/wire.rs into
   a shared `kyubi-kafka-wire` crate and add Produce plus InitProducerId there so the destination
   can leave rdkafka. Recommendation: the first once TLS/SASL/compression are needed in, the
   second only if the C build stays a problem.
7. Item 8, NATS names and storage as data: the CONNECT client name is a setup field in both NATS
   packages (out: `client_name`, default `kyubi`; in: default `kyubi-consume-in`), checked by
   kyubi-nats-common `valid_client_name`. NATS in's consumer replicas and storage kind are setup
   fields (`consumer_replicas` 0..5, default 1; `consumer_storage` memory|file, default memory);
   the simulator records the consumer configuration it was asked for and a test checks both the
   defaults and changed values reach it. The packages never create a stream; the two fixtures
   that do now read it from data: the out smoke reader from `[stream]` in
   connectors/native-nats/smoke-broker.toml (name, subjects, storage file, replicas 1, client
   name), the in fixture publisher from policy.toml (`simulator_stream_storage`,
   `simulator_stream_replicas`, `simulator_client_name`). All values equal the previous ones.
Also removed: two uncompiled byte copies (native-nats/src/wire.rs, native-rabbitmq/src/amqp.rs)
that the batch 2 rebuild had left behind after their code moved to the shared crates.
Could not run here: every Docker smoke case (no Docker); nothing against a real MongoDB, NATS,
RabbitMQ or OpenTelemetry Collector, and no https. Smoke runs needed `USER` set; the whole-repo
`--build-only` fails here on kyubi-kafka's rdkafka build (missing curl headers), unrelated; each
case was built with `--case`.

## Review
