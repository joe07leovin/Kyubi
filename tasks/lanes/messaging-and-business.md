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
