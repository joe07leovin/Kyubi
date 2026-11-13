# Lane: Claude cloud
Branch: `lane/claude-cloud-batch-1`

## Batch 1 — messaging out and in (WANT 2a3b and "Ships with")
Status: BRIEF
1-2 are destinations on the sink contract: sent only after the server's own confirmation
(JetStream ack; AMQP publisher confirm), per-key order kept.
3-5 are sources on the source contract for devices and systems that already publish: every
message is kept with its bytes and its own time where it carries one; a lost connection or a
missed sequence is reported as loss; nothing is acknowledged to the far side before it is sealed.
Shared crate allowed: none expected. Do not edit the existing kyubi-mqtt or kyubi-kafka crates.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | NATS JetStream out | `native-nats` | `nats`, exact tag |
| 2 | RabbitMQ out (AMQP 0-9-1) | `native-rabbitmq` | `rabbitmq`, exact tag |
| 3 | MQTT subscribe in (3.1.1) | `native-mqtt-in` | `eclipse-mosquitto:2.0.22` |
| 4 | Sparkplug B subscribe in (births, deaths, sequence gaps as loss) | `native-sparkplug-in` | `eclipse-mosquitto:2.0.22` |
| 5 | Kafka consume in | `native-kafka-in` | `docker.redpanda.com/redpandadata/redpanda:v24.3.18` |

## Result
1.
2.
3.
4.
5.
Could not run here:

## Batch 2 — more out, and the batch 1 brokers in (owner decision 2026-11-13: keep going)
Status: WAITING (starts when batch 1 is BUILT and its pull request is open)
Branch: `lane/claude-cloud-batch-2`, made from the batch 1 branch so its code can be reused;
its own pull request. Same rules as batch 1.
1-3 are destinations on the sink contract; 4-5 are sources on the source contract.
Shared crate allowed: one per broker family if the in and out packages of NATS or of RabbitMQ
share code (connection, credentials); never a second copy (rules.md 11).

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | MongoDB out (one document per sealed record, key = log identity and position) | `native-mongodb` | `mongo`, exact tag |
| 2 | CSV file out (append, a row counts as sent after it is flushed to disk) | `native-csv-out` | none; a temp folder |
| 3 | OpenTelemetry out (OTLP over HTTP, sent only on a 2xx reply) | `native-otlp` | none; loopback only |
| 4 | NATS JetStream consume in | `native-nats-in` | the batch 1 `nats` image |
| 5 | RabbitMQ consume in (AMQP 0-9-1, ack to the broker only after sealing) | `native-rabbitmq-in` | the batch 1 `rabbitmq` image |

## Batch 2 Result
1.
2.
3.
4.
5.
Could not run here:

## Batch 3 — business systems in (WANT 2a3a6b; owner request 2026-11-13)
Status: WAITING (starts only when main-lane task 020 is DONE on main: it supplies the
`template-business` package and the shared business suite; do not start from anything older)
Branch: `lane/claude-cloud-batch-3`, made from main at that point. Read-only adapters; no work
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
| 2 | Generic REST / JSON business records | `native-rest-business` | loopback only |
| 3 | eMaint (CMMS) | `native-emaint` | simulator from public documentation; not proven on a real system |
| 4 | SAP equipment, orders, costs (OData) | `native-sap` | simulator from public documentation; not proven on a real system |
| 5 | IBM Maximo (REST / OSLC) | `native-maximo` | simulator from public documentation; not proven on a real system |

For 3-5: cite the public documentation page each request and field comes from; where the
documentation is unclear, leave the field unmapped and say so; never guess a field's meaning.
State "not proven on a real system" in the adapter's README and tutorial.

## Batch 3 Result
1.
2.
3.
4.
5.
Could not run here:

## Review
