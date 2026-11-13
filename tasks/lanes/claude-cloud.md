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

## Review
