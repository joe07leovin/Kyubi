# Business connector contract v1

Python, C# and Java plugins will submit the same JSON envelope. Rust validates
it through `selvedge-ingest-json`; optional loopback durable ingestion is now available in `selvedge run`; see
[business durable ingress](business-durable-ingress.md). `connectors/python/selvedge_connector/contract.py` is the
reference producer, not a CMMS connector or an installed service.

See `fixtures/business/submission-v1.json` and its independent known-answer file.
Required fields: `version` (1), `scope`, `instance`, `entity_kind`, `external_id`,
`revision`, `config_digest`, `operation`, `payload_kind`, `payload_hex`,
`content_digest`. Optional `source_updated_at_ms` is a signed 64-bit millisecond
value or null. Unknown and duplicate envelope fields are rejected.

Identity components preserve spelling/case, contain 1–512 UTF-8 bytes and no
control characters. Scope identifies the dataset: changing a base URL to another
dataset must require a new scope, not silently reuse old checkpoints/identities.
`revision` is `{"strategy":"native","value":"opaque vendor revision"}` or
`{"strategy":"content_sha256","value":"lowercase payload SHA-256"}`. Prefer
native revisions. Snapshot hashing cannot recover intermediate updates or prove
deletions. Only explicit source evidence permits `operation: deleted`.

`payload_kind` is `json` or `bytes`. The former requires valid UTF-8 JSON.
`payload_hex` is lowercase hex, chosen for an unambiguous implementation in each
language without a base64 library dependency; it doubles byte size. The entity
limit is 1,048,576 bytes and the entire request limit is 2,100,000 bytes. Preserve
submitted entity bytes exactly. These are not necessarily original HTTP wire
bytes when the plugin has extracted/reserialized an object from an API page.
`config_digest` attributes configuration and is 64 lowercase hex characters.
Receipt time is assigned locally by ingress, never by a plugin.

## Identity and content hashes

All frames are an unsigned 64-bit big-endian byte length followed by those bytes.
Text is UTF-8. SHA-256 is applied to the following concatenations:

- Identity: ASCII `selvedge/business-identity/v1` + NUL; frames for scope,
  instance, entity kind and external ID; revision strategy byte (native=0,
  content=1); frame containing native revision UTF-8 or raw 32-byte digest.
- Content: ASCII `selvedge/business-content/v1` + NUL; operation byte
  (upsert=0, deleted=1); encoding byte (json=0, bytes=1); payload frame.
- Snapshot revision: SHA-256 of payload bytes alone.

Configuration, receipt time and advisory source update time do not change identity
or content. Same identity/content must return its original durable RecordRef;
same identity/different content is a conflict, never overwrite. Core classifies
these cases; the durable index and actual receipt service now enforce this through the
existing writer, within the documented retained-history capacity. A receipt type
alone proves no durability: the real writer path waits for sync, tested with a
held-sync storage gate and a crash/restart rehearsal.

## Checkpoints and capabilities

Core declares snapshot/change-feed, offset/cursor, native revisions, explicit
deletions and stable ordering separately. Vendors own these semantics. Empty
successful polls mean healthy idle, not a missing PLC sample.

`PageGate` accepts at most 500 submissions (repeated identical pairs share an ACK) and rejects
conflicting identities. Every item must have a matching durable receipt before
a cursor advances; repeated/foreign receipts cannot complete another item.
An empty page completes. The shared runtime persists page/outbox and checkpoint state with verified
ingress receipts; it never manufactures receipts. Recovery, ownership and
retention limits are documented in the durable-ingress guide.

## Development checks

```sh
PYTHONPATH=connectors/python python3 -m unittest discover -s connectors/python/tests
cargo test -p selvedge-core -p selvedge-ingest-json
```

The Rust and Python tests use the same frozen external vectors. Existing WAL
records/known answers remain unchanged. Gate 2 exercises shared HTTP mechanics
against two incompatible synthetic APIs; gate 3 connects the contract to the sole
WAL writer and acknowledges only after sync. C#/Java SDKs are not yet supplied.
