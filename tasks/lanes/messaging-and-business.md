# Lane: messaging and business
Branch: `adapters/messaging`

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
Branch: `adapters/messaging-and-files`, made from the batch 1 branch so its code can be reused;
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
Caught up with main (2026-11-13, lanes README "Catch up with main before the laptop re-check"):
merged origin/main (Cargo.lock: main's, then cargo added only this branch's crates; the old
claude-cloud.md stays deleted, its text is here). Every package file (setup, policy, versions,
rating, delivery, credentials) of the ten packages is now the compiled default handed to
`kyubi_source_process::data::toml` / `kyubi_sink_process::data::toml`, as in the templates.
The layout is one of these run-time documents, read in one place (`kyubi_sink_layout::Layout::load`
over `kyubi_sink_process::data`): the `layout` setting is now a document key in the reviewed
package data (empty = shipped `layout.toml`), never a path; the old absolute-path loader is
gone. The renamed-layout tests of the five sinks now receive their layouts as pinned package
data in a child test run (`kyubi_sink_layout::testing::with_documents`, test-support only), and
also check that an unknown key and a path are refused. Tutorials say how to supply a layout.
OTLP's address check uses main's `kyubi_http_sink::endpoint`; its client and confirmation stay
its own (no proxy, no retry, TLS 1.2 minimum, partial-success and busy replies, bounded reply),
which `kyubi_http_sink::client` / `confirmed` do not do. The five shared crates are classified
as installed-package family code (`[package.metadata.kyubi] package = true`, like
kyubi-http-sink), so `adapter_agnostic` passes and the architecture crate list holds.
Still open: `architecture` fails `installed_packages_are_discovered...` because
native-sparkplug-in depends on kyubi-mqtt (a package with a binary) for its Sparkplug protobuf
types; this predates the catch-up (the same rule failed on the branch before) and main alone
passes 15/15. The fix is to move kyubi-mqtt's `sparkplug_proto` into a library both use, which
this lane may not do (it must not edit kyubi-mqtt): main lane. tools/smoke/run.py is main's,
unchanged.

## Batch 3 — business systems in (WANT 2a3a6b; owner request 2026-11-13)
Status: WAITING (starts only when main-lane task 020 is DONE on main: it supplies the
`template-business` package and the shared business suite; do not start from anything older)
Branch: `adapters/business-systems-in`, made from main at that point. Read-only adapters; no work
orders or other writes. Each is a copy of `template-business` and passes the shared business
suite unchanged, including every field-mismatch case.
The first one is the fix the owner asked for: openMAINT stops depending on the old Python
runner. Port what connectors/python-openmaint already does (CMDBuild REST v3, cards and
workflow instances, provisioned session by reference, an expired session fails visibly) into a
native installed package; its frozen fixtures in connectors/python-openmaint/tests are the
answer key: the same records must come out. Do not delete or change the Python connector.

| # | Adapter | Folder name | Proof available |
|---|---|---|---|
| 1 | openMAINT / CMDBuild (REST v3) | `native-openmaint` | fixtures from the Python connector; a real server on the laptop |
| 2 | Tulip (tables and completion records, public API) | `native-tulip` | simulator from public documentation; not proven on a real system |
| 3 | Generic REST / JSON business records | `native-rest-business` | loopback only |
| 4 | eMaint (CMMS) | `native-emaint` | simulator from public documentation; not proven on a real system |
| 5 | SAP equipment, orders, costs (OData) | `native-sap` | simulator from public documentation; not proven on a real system |

Tulip (added 2026-11-13, owner: most plants he meets run it). Confirm every request and field
against Tulip's public API documentation before writing code; if it cannot be confirmed, stop
that adapter and say so. Its tutorial also shows the other direction with what exists today:
Tulip reading Kyubi's MQTT output, as written steps marked "not proven on a real Tulip".
IBM Maximo moves to the next batch.
For 2, 4 and 5: cite the public documentation page each request and field comes from; where the
documentation is unclear, leave the field unmapped and say so; never guess a field's meaning.
State "not proven on a real system" in the adapter's README and tutorial.

## Batch 3b — Tulip and eMaint (owner 2026-11-13)
Status: BRIEF
Branch: `adapters/business-systems-in` (the batch 3 work, pushed under that name). Batch 3 was
started before Tulip was added; it is next, as described above (`native-tulip`: tables and
completion records, read-only, every request and field confirmed from Tulip's public API
documentation, stop if it cannot be confirmed; tutorial also shows Tulip reading Kyubi's MQTT).
eMaint can now be built (`native-emaint`), from the reviewer's notes below; read on
2026-11-13 from the vendor's public reference, "eMaint X4 API v2", https://api.x4.emaint.com/
(cite that page). Anything not in these notes is unmapped or not built, never guessed.
- Server: per customer. Login returns `serverUrl`; every later call goes there, under `/api/v2`.
  `GET /version` needs no login and answers 2.0.0.
- Login: either HTTP Basic on every request, or `GET /GetLoginToken` with headers `username`,
  `password`, `XT-UserAgent`, answering `{valid, message, token, serverUrl}`; then
  `Authorization: Bearer <token>` with the same `XT-UserAgent`. A token lasts 7 days. User and
  password by `env:` reference only.
- Read: `POST /getAnyData`, JSON body: `table` (for example `WORK`), `columns` (comma-separated
  names), optional `filter` `{logic, filters:[{field, operator, value}]}`, `sortBy`
  `[{field, dir}]`, and paging by `pageNumber` + `pageSize` or `offset` + `count`. Send
  `Accept: application/json`. Answer: `{"valid": true, "message": "", "data": {"<TABLE>": [..]}}`;
  field names upper-case; dates as ISO text.
- Tables and fields seen in the reference's examples only (there is no full list; treat any
  other field as unmapped): work orders `WORK`: WO, WO_TYPE, DATE_WO, ADDDATE, TIME, ADDUSER,
  COMPID, BRIEF_DESC, WORK_DESC, WORKSTATUS, STATTYPE, ASSIGNID. Assets `COMPINFO`: COMPID,
  COMP_DESC, BUILDING, FLR_LEVEL, ROOM_SPCE.
- Not documented, so do not assume: a last-changed field (only ADDDATE, the creation date, is
  shown), a maximum page size, rate limits, how an expired token answers. Read whole snapshots
  with a sort on the id; table, columns and page size are setup data.
- A refused login answers 401 at login and 405 with message "Authentication failure" on data
  calls; 403 is a permission refusal. Treat all three as visible failures naming the reference.
- Writes exist (`/record`, `/records`, `/closeWorkOrder` and others): not used, not built.
Mark it "not proven on a real system".
SAP, checked by the reviewer on 2026-11-13 against SAP Help Portal (S/4HANA Cloud 2608 and
S/4HANA 2025 FPS02; pages under help.sap.com/docs/SAP_S4HANA_CLOUD, "Read Equipment", "Read
Maintenance Order Header", "Maintenance Order (Version 2)"). Add these as citations beside the
package ones:
- Confirmed: the equipment service path, entity set, both keys and all 12 mapped properties;
  the maintenance order path, entity set and key; 12 of 13 order properties; the cost item
  request with P_GLAccountHierarchy and /Set; both are OData V2.
- Fix: the maintenance order service the adapter calls is deprecated (cloud 2308, on-premise
  2023; SAP may switch it off about a year after). Its successor is still OData V2, at
  `/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2`, with the same entities and header properties.
  Make the service path setup data, default to version 2, keep the old path as a stated
  choice for older systems, and say in the README and tutorial which one a site needs.
  The plan path rule that forbids `;` or `=` must not block it (if it does, record the gap).
- `SystemStatusText` is missing from the old service's documentation sample but present in
  version 2 and in SAP's own client; keep it, and note that in citations.
- Not verified: the free sandbox (it answers 401 without a key). Owner to decide on a key.
Generic first (lane rule added 2026-11-13; applies to this batch before merge): SAP, Maximo,
eMaint and Tulip are profiles over generic readers, not four crates. One generic OData V2
reader (d.results, __next, key predicates, /Date()/ values) with SAP equipment, orders (old and
version 2 as two profiles, the old one marked "vendor retiring, since 2023") and costs as
data; Maximo, eMaint and Tulip as profiles of `native-rest-business`, which gains what they
need as stated choices (a POST query body, a login step that returns a token and a server
address, an API-key header, next-link or page / offset paging). Your Result gap (f) is this
same point. openMAINT keeps its own package only for what its answer key truly requires; say
what that is. If a profile cannot express something, name it in Result; do not fork the code.
Result goes under "Batch 3 Result" as item 6.

## Batch 3 Result
1.
2.
3.
4.
5.
Could not run here:

## Batch 3 — business systems in (WANT 2a3a6b; owner request 2026-11-13)
Status: BUILT (eMaint built but cannot collect, see Result item 6)
Branch: `adapters/business-systems-in`, made from main at that point. Read-only adapters; no work
orders or other writes. Each is a copy of `template-business` and passes the shared business
suite unchanged, including every field-mismatch case.
The first one is the fix the owner asked for: openMAINT stops depending on the old Python
runner. Port what connectors/python-openmaint already does (CMDBuild REST v3, cards and
workflow instances, provisioned session by reference, an expired session fails visibly) into a
native installed package; its frozen fixtures in connectors/python-openmaint/tests are the
answer key: the same records must come out. Do not delete or change the Python connector.

| # | Adapter | Folder name | Proof available |
|---|---|---|---|
| 1 | openMAINT / CMDBuild (REST v3) | `native-openmaint` | fixtures from the Python connector; a real server on the laptop |
| 2 | Tulip (tables and completion records, public API) | `native-tulip` | simulator from public documentation; not proven on a real system |
| 3 | Generic REST / JSON business records | `native-rest-business` | loopback only |
| 4 | eMaint (CMMS) | `native-emaint` | simulator from public documentation; not proven on a real system |
| 5 | SAP equipment, orders, costs (OData) | `native-sap` | simulator from public documentation; not proven on a real system |

Tulip (added 2026-11-13, owner: most plants he meets run it). Confirm every request and field
against Tulip's public API documentation before writing code; if it cannot be confirmed, stop
that adapter and say so. Its tutorial also shows the other direction with what exists today:
Tulip reading Kyubi's MQTT output, as written steps marked "not proven on a real Tulip".
IBM Maximo moves to the next batch.
For 2, 4 and 5: cite the public documentation page each request and field comes from; where the
documentation is unclear, leave the field unmapped and say so; never guess a field's meaning.
State "not proven on a real system" in the adapter's README and tutorial.

## Batch 3b — Tulip and eMaint (owner 2026-11-13)
Status: BUILT (see Batch 3 Result item 6)
Branch: `adapters/business-systems-in` (the batch 3 work, pushed under that name). Batch 3 was
started before Tulip was added; it is next, as described above (`native-tulip`: tables and
completion records, read-only, every request and field confirmed from Tulip's public API
documentation, stop if it cannot be confirmed; tutorial also shows Tulip reading Kyubi's MQTT).
eMaint can now be built (`native-emaint`), from the reviewer's notes below; read on
2026-11-13 from the vendor's public reference, "eMaint X4 API v2", https://api.x4.emaint.com/
(cite that page). Anything not in these notes is unmapped or not built, never guessed.
- Server: per customer. Login returns `serverUrl`; every later call goes there, under `/api/v2`.
  `GET /version` needs no login and answers 2.0.0.
- Login: either HTTP Basic on every request, or `GET /GetLoginToken` with headers `username`,
  `password`, `XT-UserAgent`, answering `{valid, message, token, serverUrl}`; then
  `Authorization: Bearer <token>` with the same `XT-UserAgent`. A token lasts 7 days. User and
  password by `env:` reference only.
- Read: `POST /getAnyData`, JSON body: `table` (for example `WORK`), `columns` (comma-separated
  names), optional `filter` `{logic, filters:[{field, operator, value}]}`, `sortBy`
  `[{field, dir}]`, and paging by `pageNumber` + `pageSize` or `offset` + `count`. Send
  `Accept: application/json`. Answer: `{"valid": true, "message": "", "data": {"<TABLE>": [..]}}`;
  field names upper-case; dates as ISO text.
- Tables and fields seen in the reference's examples only (there is no full list; treat any
  other field as unmapped): work orders `WORK`: WO, WO_TYPE, DATE_WO, ADDDATE, TIME, ADDUSER,
  COMPID, BRIEF_DESC, WORK_DESC, WORKSTATUS, STATTYPE, ASSIGNID. Assets `COMPINFO`: COMPID,
  COMP_DESC, BUILDING, FLR_LEVEL, ROOM_SPCE.
- Not documented, so do not assume: a last-changed field (only ADDDATE, the creation date, is
  shown), a maximum page size, rate limits, how an expired token answers. Read whole snapshots
  with a sort on the id; table, columns and page size are setup data.
- A refused login answers 401 at login and 405 with message "Authentication failure" on data
  calls; 403 is a permission refusal. Treat all three as visible failures naming the reference.
- Writes exist (`/record`, `/records`, `/closeWorkOrder` and others): not used, not built.
Mark it "not proven on a real system".
SAP, checked by the reviewer on 2026-11-13 against SAP Help Portal (S/4HANA Cloud 2608 and
S/4HANA 2025 FPS02; pages under help.sap.com/docs/SAP_S4HANA_CLOUD, "Read Equipment", "Read
Maintenance Order Header", "Maintenance Order (Version 2)"). Add these as citations beside the
package ones:
- Confirmed: the equipment service path, entity set, both keys and all 12 mapped properties;
  the maintenance order path, entity set and key; 12 of 13 order properties; the cost item
  request with P_GLAccountHierarchy and /Set; both are OData V2.
- Fix: the maintenance order service the adapter calls is deprecated (cloud 2308, on-premise
  2023; SAP may switch it off about a year after). Its successor is still OData V2, at
  `/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2`, with the same entities and header properties.
  Make the service path setup data, default to version 2, keep the old path as a stated
  choice for older systems, and say in the README and tutorial which one a site needs.
  The plan path rule that forbids `;` or `=` must not block it (if it does, record the gap).
- `SystemStatusText` is missing from the old service's documentation sample but present in
  version 2 and in SAP's own client; keep it, and note that in citations.
- Not verified: the free sandbox (it answers 401 without a key). Owner to decide on a key.
Generic first (lane rule added 2026-11-13; applies to this batch before merge): SAP, Maximo,
eMaint and Tulip are profiles over generic readers, not four crates. One generic OData V2
reader (d.results, __next, key predicates, /Date()/ values) with SAP equipment, orders (old and
version 2 as two profiles, the old one marked "vendor retiring, since 2023") and costs as
data; Maximo, eMaint and Tulip as profiles of `native-rest-business`, which gains what they
need as stated choices (a POST query body, a login step that returns a token and a server
address, an API-key header, next-link or page / offset paging). Your Result gap (f) is this
same point. openMAINT keeps its own package only for what its answer key truly requires; say
what that is. If a profile cannot express something, name it in Result; do not fork the code.
Result goes under "Batch 3 Result" as item 6.

## Batch 3c — Infor, NetSuite and Autodesk, as profiles (owner 2026-11-13)
Status: WAITING (starts only after "Catch up with main" in tasks/lanes/README.md is done for
`adapters/business-systems-in` and that branch says "caught up")
Branch: `adapters/business-systems-in`. Why: these are common across industry, and context is
only useful if it spans the systems a plant runs.
Rule 13 is the whole batch: each product is a `connectors/<name>` folder of data over the
generic reader already on this branch (`native-http-json`). No new crate and no per-vendor
code. If a product cannot be said as data, add the missing choice to the generic reader once
(a login style, a paging style, a query language in the request) and say what it was in Result.
| # | Product | What to read (read-only) |
|---|---|---|
| 1 | Infor M3, LN, CloudSuite | items, orders, production orders, equipment |
| 2 | Infor EAM | assets, work orders |
| 3 | Oracle NetSuite | items, work orders, purchase and sales orders, assemblies |
| 4 | Autodesk Vault, Construction Cloud, Fusion | documents and drawings with revision, parts lists, which part belongs to which |
First step, before any profile: for each vendor, find out from its public documentation
whether its products share one login and one style of API. Write the answer, with the page it
comes from, at the top of Result. That decides whether a vendor is one profile family or
several; the owner was told this is not yet checked.
For every profile: each request, entity, key, paging and login fact cites the public page it
comes from; where the documentation is unclear the field stays unmapped and is listed; nothing
is guessed. Logins by `env:` reference only. Each profile states the far-side versions it
speaks and any the vendor has announced the end of, with date and page (WANT 2a3a6a). Each
passes the shared business suite against a simulator built from the documentation, and says
"not proven on a real system" in its README and tutorial.
Autodesk is engineering knowledge, not business records: its documents and part structures
arrive as proposals for context (which drawing documents which asset, which parts an asset
has), each showing its source and revision; nothing is added to the model without a person.
Don't: writes of any kind; engine edits; a vendor name in shared code.

## Batch 3 Result
1. native-openmaint: BUILT. Native CMDBuild REST v3 reader of cards and workflow instances,
   provisioned session by reference, an expired session (401) fails visibly naming the reference,
   no retry, value never echoed. Answer key: the same records as the Python connector's frozen
   fixtures and its live output run side by side (11 of 12 fields equal; identity and content
   digests equal; `config_digest` differs on purpose because the native settings are a different
   document, and the contract keeps it out of identity and content). Shared business suite 14/14
   unchanged; 22 tests; smoke PASS short/deep. Real-server case `native-openmaint-real` written
   (skipped unless `KYUBI_OPENMAINT_ENDPOINT` and `OPENMAINT_SESSION` are set), not run here.
   The Python connector is unchanged.
2. native-rest-business: BUILT. Any HTTP JSON list API: record array, id and revision by JSON
   pointer (or content revision), paging none / next link (same origin and resource only) /
   page+size / offset+limit, all bounded by policy; header token by `env:` reference only. Field
   table is operator data; unmapped fields stay raw. Reuses the shared reader, HTTP read,
   traversal, outbox and mapping. Suite 14/14 + 11 own tests; smoke PASS short/deep. Loopback only.
3. native-emaint: STOPPED (rule 4 spirit). The public eMaint X4 API v2 reference exists
   (api.x4.emaint.com, a Postman documenter page) but its hosts (api.x4.emaint.com,
   documenter.gw.postman.com, www.emaint.com) are blocked from this sandbox, and search snippets
   document no request body, table or field name; no read request could be implemented honestly.
   Nothing built. Needs those two hosts allowed (or the published collection JSON), then a rebuild.
4. native-sap: BUILT, not proven on a real system. OData V2 read-only snapshots of API_EQUIPMENT
   Equipment, API_MAINTENANCEORDER MaintenanceOrder and MaintOrderActlPlndCostItm
   (P_GLAccountHierarchy)/Set; `$select` of cited fields only; server-driven `__next` paging on the
   same origin and path; Basic or bearer by `env:` reference. Fields cited (citations.json) from
   SAP's published generated clients on npm (SAP Developer License, read as documentation only;
   no SAP code copied or linked: owner to confirm this is acceptable), the Apache-2.0 SAP Cloud
   SDK and SAP pyodata; api.sap.com and help.sap.com were unreachable here, so changes since the
   2022 clients are unverified. Undocumented fields unmapped with reasons. Suite 14/14 (equipment)
   + 7 own tests; smoke PASS short/deep.
5. native-maximo: BUILT, not proven on a real system. Read-only MXAPIASSET over the Maximo REST
   API (lean JSON, oslc.select/orderBy/pageSize/where, nextPage paging checked against pagenum),
   `apikey` header by `env:` reference. Every request and field cited (README, mapping-sources.json)
   from IBM's public Maximo REST API guide, read from its published gh-pages source on GitHub
   because the site and ibm.com/docs were unreachable here. Work orders not built: the guide gives
   no response fields for them. Suite 14/14 + 7 own tests; smoke PASS short/deep.
6. Batch 3b and generic first (rules.md 13): vendors are now profiles over two generic readers.
   OData: crates/native-sap became the generic OData V2 reader `native-odata` (d.results,
   __next on the same origin and path, key predicates, matrix parameters, $select from the
   mapping, Basic/Bearer via kyubi-http-authorization). SAP is the data-only folder
   connectors/native-sap: equipment; maintenance orders on `API_MAINTENANCEORDER;v=2` (default) and
   on the old service ("vendor retiring, since 2023"); cost items on both. SAP fix applied: the
   service path is profile data; the reviewer's SAP Help Portal pages are cited (page titles, no
   deep links) and SystemStatusText noted; the shared path rule allows `;` and `=`, so no gap.
   The shared suite runs once per profile (equipment 14; orders and costs 11 each, the skipped
   cases named with reasons in suite files). 23 tests; all five SAP smoke cases PASS short/deep.
   REST: `native-rest-business` is the one installed package for REST / JSON business systems; its
   settings gained, as data: POST query body template, login step returning a token and server
   address (HTTPS, optional allowlist), plain/reference/Basic headers, accept check, page/offset
   paging with or without a stated position, "more" pointer or total, same-origin next links,
   documented refusal codes with messages. Maximo and Tulip are data-only folders (their crates
   removed; Tulip now reads whole tables by offset). eMaint (`connectors/native-emaint`) is built
   from the reviewer's notes only (https://api.x4.emaint.com/ cited; anything else unmapped; whole
   snapshots sorted on the id) but CANNOT COLLECT: the shared read transport is GET-only and a
   read plan has no body, so its POST /getAnyData is planned and simulated, not sent; its smoke
   case SKIPs naming that gap. The shared suite runs for all four REST profiles from one test
   (57 cases). 71 tests; smoke PASS short/deep for native-rest-business, native-maximo,
   native-tulip; native-emaint SKIP (POST gap). Not proven on a real system: SAP, Maximo, Tulip,
   eMaint. Tulip completion records still not built (no documented endpoint).
   openMAINT keeps its own package only for what its answer key needs: the Python-compatible
   record rewriting (sorted keys, Python escapes and number forms) so identity and content digests
   equal the old connector's, the old connector's exact cursor text, and its strict integer `_id`
   and `_type` per-record checks. Its offset paging and expired-session message could now be a
   profile. Its real-server smoke case now declares the fields every case must (stand-in announces
   KYUBI_OPENMAINT_ENDPOINT); it still skips without that variable.
   One installed generic package serves all its profiles; the profile (settings + mapping) is
   chosen at collection and bound into each record's profile digest.
7. Coupling audit (2026-11-13, items 1-4 of messaging-and-business.md "Coupling audit"):
   - Item 3, one HTTP JSON reader across both lanes. Agreed name: `native-http-json`
     (crates/native-http-json; connectors/native-http-json holds only the package's policy,
     setup form and reference README; connectors/native-rest-business is now only the demo
     profile). The manifest model gives one package exactly one `contract` and one
     `resources` kind, so one installed package cannot be both this business-v1 reader and a
     source-v4 signals source. The one reader is therefore the crate's library
     `native_http_json` (settings model with `{var}` templates, request plan, paging, records
     pointer, header references, Basic, login step, refusals, next-link checks), installed here
     as the business package and used as a library by the signals package. What the other lane
     (`adapters/sql-rest-csv-in`, `native-rest-in`) must change: (1) add
     `native-http-json = { path = "../native-http-json" }` to crates/native-rest-in/Cargo.toml;
     (2) replace its own `endpoint`/`resource`/`token` request building with a settings
     document of this reader's shape (`list_path`, `query`, `headers` with `reference`,
     `paging: none`, optional `login`), parsed by `native_http_json::RestSettings::parse` and
     planned by `native_http_json::plan(&settings, None)`; (3) open the transport with
     `native_http_json::host::connect` (passing a `business_reader::Limits` built from its
     policy; only `http` and `plan` are used) and a resolver over its `CredentialValues`, and
     fetch with `host::fetch` (refusal messages and `accept` checks come with it); (4) keep only
     what is signals-specific in its crate: the pointer-to-channel selection, timestamp,
     source-v4 backend, rating and credential declaration; (5) its README says it is the
     signals entry point of the HTTP JSON reader, and a vendor polled for signals is a
     settings file, not code. Nothing in this branch edits that lane.
   - Item 1, openMAINT is a profile. crates/native-openmaint is removed;
     connectors/native-openmaint is a data-only folder (cards, workflow instances, the laptop
     demo's real settings, mapping, citations, README, record, two smoke cases) over
     `native-http-json`. Offset paging with `start`/`limit`, the path template, the session
     header by `env:` reference, records under `/data`, the `/meta/total` pointer, the accept
     check on `/success`, the sort parameter and the 401/403 messages were already expressible
     and are now settings. What the answer key truly needed, now stated generic choices written
     once in the generic reader (not openMAINT code): (a) `payload: canonical`, re-encoding each
     record with sorted keys, compact separators and Python-compatible text and number forms
     (the old canonical module, moved), so identity and content digests equal the Python
     connector's; (b) a continuation text template (`paging.cursor`, e.g.
     `{"class":"{class}","limit":{limit},"offset":{offset}}`) that is emitted and accepted
     back only exactly, giving the old cursor text; (c) per-answer and per-record `checks`
     (kind, exact value with `{var}`, integer bounds, optional) plus `distinct_identities`,
     giving the strict integer `_id` from 1 and `_type` equal to the class, `/data` an array and
     `/meta` an object. Small generic additions it also used: `{var}` in `entity_kind`,
     query parameters `after_paging`, `endpoint_suffix` (REST v3 only), `--preview`, and a
     missing credential named before any request. The answer-key test moved to
     crates/native-http-json/tests/answer_key.rs and runs over the openMAINT profile: frozen
     fixtures and the live Python connector give equal identity and content digests, plan and
     cursor (7 tests). The Python connector is unchanged.
   - Item 2, OData is profile data. crates/native-odata, connectors/native-odata and its
     tutorial are removed; the five SAP profiles are settings files in connectors/native-sap
     run by `native-http-json`. OData V2 is stated per file: records `/d/results`, next-link
     pointer `/d/__next` with `endpoint_origin` (absolute links only on the endpoint's own
     origin, path exactly the list resource below the endpoint, relative links resolved),
     `select` (`$select` built by the collecting host from the mapping, `except` `__metadata`),
     key predicate and matrix parameter as path templates (`Set(P_GLAccountHierarchy='{hierarchy}')`,
     `API_MAINTENANCEORDER;v=2`) with `double_in_path: "'"`, `status` printed at collection
     ("vendor retiring, since 2023"), and the login style as headers (Basic or Bearer by
     reference, `real-settings-equipment.json`). `/Date()/` needed no code: mapping patterns
     check it. Generic code added once: those five settings and the host-set `endpoint`. OData
     V4 is expressible the same way (`records: "/value"`, `next: "/@odata.nextLink"`); no V4
     profile shipped because none is cited. SAP citations moved to the generic citation shape
     (per settings file and per mapping field; the two unreachable hub pages are marked so).
     The shared suite now runs once per profile part in child runs, skips named with reasons in
     each `profile.json` (`not_expressible`): 10 parts, 128 shared cases (equipment, demo,
     Maximo, Tulip, eMaint, openMAINT 14 each; SAP orders and costs 11 each). Package policy is
     the larger of the two old ones (500 entities per page and outbox, 1000 pages).
   - Item 4, openMAINT's limits are policy data. The generic reader gained one stated choice,
     `policy` in a profile's settings: `page_size {min, max}` and per-variable
     `{max_bytes, pattern}` (anchored regular expression), checked whenever settings are read,
     on top of the package's `policy.toml` budgets. openMAINT's settings state page size 1..200
     and class names `^[A-Za-z_][A-Za-z0-9_]*$` of at most 128 bytes; nothing in code names
     those numbers. The answer-key test checks both bounds and both sides of each.
   - Gaps after items 1-4 (main lane; shared code not edited): (g) eMaint's POST query still
     cannot be sent (shared transport GET-only, read plan has no body), its smoke case SKIPs;
     (c) one-pointer identity (SAP cost items use `__metadata/uri`); (d) plan segments forbid
     `/` and `%`; (a) business manifests cannot declare credentials. Gap (b) no longer forces
     package code: the reader drives the shared traversal with its own read step once, for every
     profile. Not run here: any real openMAINT, SAP, Maximo, Tulip or eMaint; Windows forms.
8. Caught up with main (2026-11-13, lanes README "Catch up with main before the laptop
   re-check"). Merged origin/main (Cargo.lock: main's, then cargo added this branch's crates;
   tasks/lanes/claude-cloud.md kept deleted, its Batch 3 / 3b text moved here). Item 2: the
   package's policy.toml and setup.toml are now the compiled defaults handed to
   `kyubi_process::data::toml` (the one business loader, as crates/template-business does), and
   the plugin child gets the same reviewed data (`kyubi_process::data::environment()`). Profiles,
   settings, mappings and record fixtures stay run-time files chosen at collection; they are all
   read through one bounded read over the shared `kyubi_fs::read_bounded` (the two private copies
   and the unbounded profile.json read removed); citations are read by tests only; no second
   loader. New test runtime_documents.rs: a replaced setup form is used without a rebuild, a
   malformed policy is refused naming the document. Item 3: `adapter_agnostic` passes. Item 4:
   `kyubi-http-sink` is a destination's POST and has no reader part; main has no Basic/Bearer
   helper, so `kyubi-http-authorization` stays, now marked a shared package library like
   `kyubi-http-sink` (this fixes two `kyubi-connectors` architecture failures that predate the
   merge: unexpected workspace crate, and native-http-json crossing its ports). Item 5:
   tools/smoke/run.py not edited by this branch. fmt, clippy -D warnings and tests pass for
   native-http-json and kyubi-http-authorization; smoke cases as before (eMaint SKIP for the POST
   gap, openMAINT-real SKIP without a server). The generic package declares no business
   presentation (`presentation.toml`, new on main): labels belong to a profile, and the
   declaration is per package, so previews show "Selected resource".
Gaps for the main lane (shared code not edited):
(g) The shared read transport is GET-only and a read plan has no body: eMaint's POST query cannot
be sent (main-lane decision). (a) Business manifests cannot declare credentials (`validate_credentials` allows Signals and Sink
only): every adapter uses reference setup fields without a declaration.
(b) The shared collect step does not pass the page cursor (or the HTTP status) to the page
decoder: page/offset paging needs the response to state its position; openMAINT drives the shared
traverse with its own read step (about 25 lines that mirror collect) to keep offset paging and the
expired-session status. Passing cursor and status would remove that.
(c) Snapshot identity is one JSON pointer: composite keys (SAP equipment period, nine-part cost
key) cannot be expressed; SAP uses `__metadata/uri` for cost items (contains the host name).
(d) Plan path segments forbid `/` and `%` (SAP hierarchy names with `/` refused); repeated query
names in a next link are refused.
(e) The shared suite's unit/number cases assume such fields exist and arrive as strings: Maximo's
asset has no documented unit field (the case uses a date offset), SAP orders and costs are covered
by package tests.
(f) Shared-helper candidates kept inside packages, to consolidate in one place: next-link checks
(REST, SAP, Maximo), header token or API key from an `env:` reference, small query-string
parsing in simulators, Python-compatible record rewriting (openMAINT).
Could not run here: any real openMAINT, SAP or Maximo system; Windows / PowerShell tutorial steps
(Linux forms run); Docker (none needed). Smoke runs needed `USER` set.

## Review

### Batch 1 — reviewed 2026-11-13 on the laptop: REDO, not merged (branch at f432e1f)
Passed here: fmt; clippy on the six crates; 46 tests including the unchanged shared suite for
all five; loopback smoke at both depths for NATS, RabbitMQ, Sparkplug in and Kafka in; real
NATS 2.10.22, Sparkplug in on mosquitto 2.0.22 and Kafka in on Redpanda v24.3.18 in Docker at
both depths. Every file is inside the lane's folders; one shared MQTT crate, no copies; no
outside libraries; authors corrected. Tutorials are one per adapter and read well. Volumes
3 -> 3, no containers left.
Fixes before merge:
1. MQTT in does not sustain the rate it declares. Declared 100 values/s; measured 88, 96 and 99
   on the laptop, so `mqtt-in` and `mqtt-in-mosquitto` fail the shared source contract at both
   depths (three runs). The fixture publishes on a 10 ms timer, which Windows stretches. Declare
   a rate with real margin, or drive the fixture so the rate does not depend on timer precision.
2. RabbitMQ fails against the real broker: `native-rabbitmq-broker` ends "deadline elapsed" and
   its log repeats "container ... is not running". The broker itself starts in 7 s with this
   config under the same memory and CPU limits, so the fault is in the fixture or the adapter
   during the run. Find it; the case must PASS on Windows Docker. ANONYMOUS login is still
   unconfirmed against a real 4.x broker.
3. Kafka in skips. It starts at the newest record each time collection starts, so records
   published while Kyubi was stopped are never read and nothing says so. tasks/lanes/README.md
   now says: never skip, repeating is allowed. Keep a position, replay from it, record a gap when
   the records are gone. Also keep record keys (they carry identity for most producers).
For the owner to know (stated honestly by the lane, not faults against the brief): all five
are plaintext only, no TLS, so not for a real plant yet; Kafka in cannot read compressed
batches, which most real topics use, and records each as a gap. Both need a follow-up before
these are sold as ready. The lane's four contract gaps (no sealed confirmation to a source; a
node death widened to the whole source; fixed refusal codes; payload limit not told to the
package) go to the main lane.

### Batch 2 — reviewed 2026-11-13 on the laptop: REDO for one fault, not merged (branch at 7f42a7a)
Passed here: fmt; clippy on the ten new or extended crates; 70 tests including the unchanged
shared suite for all five new adapters and the two batch 1 sinks again; loopback smoke at both
depths for CSV out, OTLP out, MongoDB out, NATS in and RabbitMQ in; real MongoDB 7.0.14 and
real NATS in (nats 2.10.22) in Docker at both depths. Shared code went into three small crates
(AMQP, NATS, source position), no copies. Volumes 3 -> 3, no containers left.
Fix before merge:
1. Both RabbitMQ real-broker cases fail the same way as in batch 1: `rabbitmq-in-broker` and
   `native-rabbitmq-broker` end "deadline elapsed" at both depths. One fault in the shared
   broker fixture or the AMQP code; fixing batch 1 fix 2 should clear both. Re-run both here.
2. Shovel (owner 2026-11-13: plants he meets move data between brokers with RabbitMQ's Shovel
   plugin). After fix 1, add one real-broker smoke case: two brokers, the Shovel plugin on one,
   a shovel between them. RabbitMQ out publishes to the first and the records are counted on
   the second; RabbitMQ in reads from a queue the shovel fills. Shovelled messages carry extra
   headers and can arrive twice after a broken link: both must be handled as the lane rule
   says (never skip, a repeat is recognisable). The tutorial for each RabbitMQ adapter gains a
   short "through a shovel" section. No new adapter and no engine edits.
3. NATS leaf nodes (owner 2026-11-13, from an OT engineer: plants run a small NATS server on
   site joined outward to a central one as a leaf node). One real-server smoke case: a hub and
   a leaf, each with JetStream in its own domain. NATS out publishes at the leaf and the
   records are counted at the hub; NATS in reads at the leaf a stream that lives at the hub.
   Both adapters gain an optional JetStream domain setting (empty = today's behaviour). With
   the link cut and restored nothing is lost and a repeat is recognisable. Each NATS tutorial
   gains a short "on a leaf node" section. No new adapter and no engine edits.
Carried from batch 1 (this branch contains batch 1): MQTT in rate, Kafka in skipping. Batch 2
cannot merge before batch 1. Tutorials not yet followed step by step for this batch; do that
at the re-review.

### Coupling audit, 2026-11-13 (owner: "check what is implemented for tight coupling"; rules.md 13)
Read from the branches, top items verified by the reviewer.
Business systems in (`adapters/business-systems-in`): SAP, Maximo, eMaint and Tulip as profile
folders is right. Before merge:
1. `native-openmaint` is still a vendor crate (about 1,000 lines) for what a REST profile can
   say: offset paging with `start` / `limit`, a path template, a session header, records under
   `/data`, a total pointer, an accept check on `/success`. Make it a profile; put into the
   generic reader, once, only what the answer key truly needs (say what that was).
2. `native-odata` fixes the next-link place (`/d/__next`) and so only speaks OData V2. The
   next-link pointer, the select parameter and the login style are profile data, so V4 is a
   profile, not code. Prefer one generic HTTP JSON reader with OData as profiles of it.
3. One generic HTTP JSON reader across both lanes: `native-rest-in` on the other lane becomes
   a profile of yours. Agree the crate's name in your Result.
4. openMAINT's limits (page size 1..200, name length 128) are policy data.
Messaging and files (`adapters/messaging-and-files`; `adapters/messaging` is contained in it,
so only this one merges), before merge:
5. Names a receiver's owner may want to change are fixed in code in five sinks: message
   headers (`Kyubi-Log`, `Kyubi-Key`), OTLP attributes (`kyubi.sequence` ...), MongoDB document
   fields (`log`, `key`, `kind`, `evidence`), the CSV header. One shared field-naming file
   (the "layout" the database lane is building; use the same idea and say so), shipped
   default equal to today's names.
6. The message-key code is copied five times here and once on main: one shared place.
7. Two Kafka stacks: `native-kafka-in` has its own wire code while main's Kafka destination
   uses a library. Say in Result why, or move to one.
8. NATS stream replicas and storage kind, and the client name, are setup data.

## Laptop re-check 2026-11-13 21:15, `adapters/business-systems-in` 96ac15f: MERGED
No engine edits: one generic reader (`native-http-json`), one small shared piece for HTTP
logins, and each product as a folder of data. Format, lint, tests, the guard and the business
suite pass. Smoke PASS, short and deep: the generic REST profile, openMAINT, Tulip, Maximo and
five SAP cases (equipment, orders and costs, current and retiring versions).
Not working yet, said honestly by the package: eMaint SKIPs. Its profile reads with a POST
query and the shared read transport sends GET only, so nothing is sent. That is one missing
choice in the shared transport (a read may carry a body), to add once, on the main lane.
Not run: `native-openmaint-real`, which needs the owner's own openMAINT containers.
All of these are built from public documentation against simulators: not proven on a real
system.

## Main-lane fix — a read may carry a body (2026-11-13 night)
Status: BUILT
Branch: `main-work/read-with-body`, made from origin/main. Shared code, so keep it small.
Why: eMaint is on main but cannot read. Its profile asks with a POST query; the shared read
transport (`crates/kyubi-ingest-json/src/http_read.rs`) sends GET only and a read plan has
no body, so nothing is sent. Other systems ask the same way (a query language in the request).
Change: a read plan may state a method from a small closed set of read-safe choices and an
optional bounded body, declared by the profile as data. The transport keeps every guard it
has today (fixed origin, no redirect, no proxy, no automatic retry, bounded sizes, admission
released on cancel). A body-carrying read is still a read: it is refused unless the profile
declares it, and the durable-ingress POST the host already has stays separate. No vendor name
in shared code; the guard passes.
Check: format, clippy -D warnings, tests of the touched crates; the shared business suite
passes for every profile on main; the `native-emaint` smoke case now PASSES, short and deep,
where it SKIPs today; a profile that declares a body over the size limit is refused with its
cause. Say in Result what the cloud could not run.

### Result
What changed:
- Shared read plan (`kyubi-ingest-json` `plugin/read.rs`): a plan may state `method` from a
  closed set (`get` default, `post`) and an exact `body`; POST always carries a body, GET
  never does; any other method or combination is refused at decode.
- Shared read transport (`http_read.rs`): `get` became `read`. A plan with a body is sent only
  when the trusted host config declares it (`HttpReadConfig.read_body`: method plus content
  type, from the profile's data); otherwise `Undeclared`, before any connection. The body is
  bounded by `http.request_body_bytes`, a policy number (absent = no body allowed; a
  declaration without it, a declared GET, a bad content type or a fixed Content-Type header
  beside it is a configuration error). Every guard stays: fixed origin, no redirect, no proxy,
  no retry, bounded sizes, admission released on cancel. The durable-ingress POST
  (`post_submission`) is untouched and separate.
- `native-http-json`: the POST gap path is gone (`POST_GAP`, `--sendable`, the test-only POST
  client in the suite rig). A `method: post` profile plans its body as part of the plan and
  sends it through the shared transport as `application/json`. A profile whose body is over
  the policy limit is refused at settings check: "The POST query body is N bytes, over the
  policy limit of M bytes (http.request_body_bytes); nothing is sent". Policy data:
  `connectors/native-http-json/policy.toml` `request_body_bytes = 65536`. No vendor name in
  shared code.
- `native-emaint` smoke case: the `--sendable` prerequisite (it existed only for the gap) is
  dropped; the case gives fixture `EMAINT_USERNAME`/`EMAINT_PASSWORD` values for the
  collector's login references. READMEs and the two tutorials say it now collects.
Checks (cloud, `KYUBI_SKIP_DOCKER_TESTS=1`): fmt --check clean; clippy -D warnings clean for
kyubi-ingest-json, native-http-json, template-business, kyubi-bin (all targets).
Tests: kyubi-ingest-json all pass (http_read 14, including 5 new: POST read sends exactly its
body and content type; undeclared or mismatched body refused before network; over-limit body
and unbounded declaration refused; POST reads follow no 303/307/308 redirect and are not
retried after 503 or a dropped connection; POST reads ignore proxy variables, checked in a
child process); native-http-json all pass (profiles 19, conformance 15, answer_key 7,
runtime_documents 2; new: eMaint's POST read through `host::fetch`, body over the policy limit
refused with its cause); template-business conformance 14; kyubi-bin run_business 6. Shared
business suite: every profile part passes (128 shared cases, eMaint included).
Smoke: PASS short and deep for native-emaint (SKIP before), native-rest-business,
native-maximo, native-tulip, native-openmaint, the five native-sap cases and
template-business.
Guards: `adapter_agnostic` passes. `kyubi-connectors --test architecture`: 13 pass, 2 fail,
both already on origin/main (this change edits no Cargo.toml, and the test reads only the
workspace manifests): `workspace_has_the_expected_crates` (`kyubi-push-source` is not in its
list) and `installed_packages_..._leaf_infrastructure` (`native-telegraf-in` depends on
`kyubi-push-source`).
Not run in the cloud: Docker cases (none of the business profiles has one) and no real eMaint
server (the profile is still not proven on a real system).

## Laptop re-check 2026-11-14 05:00, `main-work/read-with-body` ac53d8b: MERGED
A read may carry a body when the profile declares it; a plan that states another method or a
body without that declaration is refused, and the transport keeps its guards (fixed origin,
no redirect, no retry, bounded sizes). Format, lint, tests and the guard pass. Smoke PASS,
short and deep: `native-emaint` (it SKIPped before), openMAINT, Tulip, Maximo, SAP orders, the
generic REST profile and the business template.
To watch: `native-rest-business/short` failed once with "plugin process timed out" and passed
on two re-runs straight after; a timeout that is too tight for this laptop under load.

## Task 023 sealed-through follow-up (2026-11-14)

Branch `adapters/messaging-and-files` merges origin/main at `573044d` (merge
`23b77c4`). Kafka and NATS now offer bounded position tokens, block another Read
while one is outstanding, and save their position only on the exact sealed-through
receipt. Open restores the verified WAL token, never an ahead local cache. Wrong
and duplicate receipts are refused. Kafka tokens include every partition.

RabbitMQ ACKs only the returned delivery prefix, on its receipt and on the same
connection generation. A synchronous broker barrier observes ACK processing before
forgetting reconciliation evidence. Resume reconciles redeliveries using stable,
nonempty producer message IDs and content fingerprints; changed content is preserved.
Messages without that ID fail visibly without ACKing them or later deliveries.

MQTT retains its QoS 0 subscription. A bounded, checksummed pending observation
batch is durably staged before offering it; this is unconfirmed data, not confirmed
progress. Only the receipt saves its confirmed sequence and clears the pending batch.
The WAL token reconciles a lost receipt. Restart replay preserves admitted observations
and reports the live-intake gap, without claiming the current link is healthy. This
adds no persistent MQTT session or recovery of publications made while offline.

The focused tests use the shared source replay exercise and actual installed source
processes with an in-memory log store, checking death before sealing, death after
sealing before receipt, resume, and subsequent drain. The drain now appends and seals
every prefetched positioned batch before returning its receipt, rather than dropping
pending events. This does not replace the full WAL-backed qualification. The shared
reply budget also reserves JSON escaping of opaque tokens (regression covered).

Checks: all four focused shared replays pass; Kafka 6, NATS 9 and RabbitMQ 8 event
tests pass, including explicit receipt gates, resume and RabbitMQ missing-ID/no-ACK.
MQTT pending journal tests pass (2). All-target Clippy passes for the four adapters,
Sparkplug, source-process, source-position and mqtt-subscribe; formatting and the core
adapter-agnostic guard pass. Shared source-process unit tests: 7 pass, one blocked below.

Could not run to completion: full WAL-backed source qualification for all four adapters
and Sparkplug, plus the shared outage unit test: the real WAL storage guard refuses
this cloud's overlay filesystem (`UnsafeStorage`). No guard or durability override was
used. Other MQTT conformance tests (3) and Sparkplug tests (6) pass. Real external
brokers, Docker smoke cases (`KYUBI_SKIP_DOCKER_TESTS=1`) and Windows were not run.
Loopback protocol fixtures and actual adapter processes were run.
