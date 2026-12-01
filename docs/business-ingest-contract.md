# Business connector contract v1

Python, C# and Java plugins will submit the same JSON envelope. Rust validates
it through `kyubi-ingest-json`; optional loopback durable ingestion is now available in `kyubi run`; see
business durable ingress. `connectors/python/kyubi_connector/contract.py` is the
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

- Identity: ASCII `\x73elvedge/business-identity/v1` + NUL; frames for scope,
  instance, entity kind and external ID; revision strategy byte (native=0,
  content=1); frame containing native revision UTF-8 or raw 32-byte digest.
- Content: ASCII `\x73elvedge/business-content/v1` + NUL; operation byte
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
cargo test -p kyubi-core -p kyubi-ingest-json
```

The Rust and Python tests use the same frozen external vectors. Existing WAL
records/known answers remain unchanged. Gate 2 exercises shared HTTP mechanics
against two incompatible synthetic APIs; gate 3 connects the contract to the sole
WAL writer and acknowledges only after sync. C#/Java SDKs are not yet supplied.

---

## Durable business delivery: development milestone

The vendor-neutral path is now:

```text
vendor page → plugin entity encoder → bounded SQLite outbox
                                      ↓ authenticated local HTTP
                         existing kyubi run / sole raw WAL writer
                                      ↓ sync complete
                         original RecordRef + envelope hash receipt
                                      ↓ all page items accepted
                            atomic checkpoint advancement
```

The SDK supports arbitrary business entity kinds. There is no openMAINT endpoint
or vendor schema in the Rust writer, outbox, HTTP adapter or delivery runtime.
Python, C# and Java can implement the same [wire contract](business-ingest-contract.md).
A real vendor connector, domain projection and business MQTT events remain future
milestones. This is not a real CMMS demo or a production qualification claim.

### Enable explicitly in the existing run process

Create a policy file outside the repository:

```json
{
  "bind": "127.0.0.1:18840",
  "token": "env:KYUBI_BUSINESS_TOKEN",
  "sources": [{"scope": "plant-a", "instance": "cmms-1"}],
  "capacity": 10000
}
```

Set `KYUBI_BUSINESS_TOKEN` in both processes to the same randomly generated
32–256 character printable ASCII credential, using your normal secret mechanism.
Do not put its value in the policy, source code, shell history or audit notes.
The source API credential and ingress credential are separate secrets.

```sh
kyubi run --business-ingress /absolute/path/ingress.json
```

Use the usual workspace/config selection. The ingress is disabled without this
flag. Loopback interfaces only; no remote bind, redirects, browser API, CORS or
anonymous access. The existing read-only API is unchanged. Policy source scopes
are an allowlist, not a multi-tenant authorization system. Policy changes require
a restart for now and are not live audited activation events.

`POST /business/v1/observations` accepts one v1 JSON envelope, Content-Type
`application/json`, a single Content-Length and an Authorization Bearer header.
Only this restricted HTTP/1.1 request form is supported; no chunked encoding,
Expect or persistent/pipelined requests. Header limit 8 KiB, body limit 2,100,000
bytes, four active handlers, eight pending writer requests. Each handler has a
five-second total deadline; a timed-out/lost response must be retried unchanged.
Already queued submissions are drained by the writer on normal shutdown.

Success (201 new, 200 duplicate) carries version=1, durable=true, identity_digest,
content_digest, record_ref={log,seq}, record_hash. A duplicate returns the original
reference/hash, including across restarts. Conflicting content gives 409;
exhausted index capacity 507; invalid envelope 422; wrong credential 401;
unapproved scope/instance 403; unavailable writer 503. Error bodies disclose no
source payload, token or conflicting stored content. A receipt is a response from
the trusted local writer, not a signed remote attestation.

### Durability and recovery

The ingress port reaches the existing sole writer through a separate bounded
queue, never the internal runtime-control audit queue. `WalWriter.append` syncs
before receipt release. Business records use code 13 in the same raw chain as
PLC records. Source adapters remain read-only; no command approvals or writes
are enabled. The raw WAL lock prevents a second process owning the same log.

On startup, the enabled service rebuilds its bounded identity/content/ref/hash
index by streaming verified retained WAL records. It never silently evicts.
`capacity` permits 1–1,000,000 identities. A new identity at capacity is refused;
existing duplicates/conflicts remain recognizable. Increase capacity explicitly
when required. Reducing it below retained history refuses startup. This milestone
has no automatic dedupe expiry, compaction or retention administration and makes
no 72-hour or unbounded exactly-once guarantee. Recovery assumes the same retained
authoritative WAL, not an empty replacement chain. Never delete it to clear an
outbox error. Enabling ingress permits 2 MiB writer batches so a maximum-sized
business payload plus metadata fits; without ingress the existing limit remains.

Python `Outbox` uses SQLite FULL synchronous transactions and a separate local
exclusive owner database. A second owner is refused, including another process.
Ownership is released by process exit; do not delete `.owner` while running.
Local filesystems only; distributed/network filesystem leasing is unsupported.
The outbox binds its immutable scope/instance. Change scope when replacing the
source dataset, even if object IDs overlap. Limits default to 500 submissions and
32 MiB serialized page bytes. Exhaustion refuses the entire page without moving
the cursor. Physical SQLite files can retain reusable free pages after deletes;
this is bounded transport state, not a second authoritative history.

Each page is staged atomically before delivery. Matching receipts persist per
item; checkpoint update and deletion of the fully acknowledged page share one
transaction. On restart, pending bytes are retried before another source page is
read. A crash after WAL sync but before receipt retention simply retries and
gets the original reference. The shared `poll_to_outbox` helper resumes the
checkpoint and keeps vendor entity extraction in an injected encoder.
Authenticated empty pages can advance a cursor and represent healthy idle.
Snapshot/offset API limitations (intermediate updates, moving pages, deletions)
remain vendor capabilities, not guarantees manufactured by the outbox.

### View and rehearse

Business records are readable through `kyubi read`, verifiable through
`kyubi verify`, and visible in F3 Inspect inside `kyubi open`, including
identity, revision, attribution, digests and a bounded exact-byte payload preview.
Business-specific Operate health, reviewed asset links and Kyubi Host projection are
not implemented by this milestone.

```sh
# From the source repository, with an already built current binary:
python3 tools/business-demo/rehearse.py --binary /absolute/path/to/kyubi
PYTHONPATH=connectors/python python3 -m unittest discover -s connectors/python/tests -v
```

The disposable loopback rehearsal proves two concurrent deliveries share one
record, partial page retention, lost receipt, a process crash/reopen, original
receipt recovery, checkpoint advancement, auth/conflict/capacity refusal, read
and chain verification. It creates no Docker environment or active demo state.
On Windows the rehearsal uses process termination for recovery; graceful signal
shutdown is additionally exercised on Unix. Native Windows/Linux execution and
power-loss/hardware qualification remain release checks.


---

## Native HTTP read transport

`kyubi-ingest-json::http_read` provides the Rust-owned GET primitive for
generic endpoints and vendor-plugin read plans. It is not yet the active
TUI business runner. The Python compatibility runner and its existing
outboxes/checkpoints remain in place.

Trusted deployment configuration supplies the base API directory, fixed
headers, certificate trust, timeout, byte budgets and per-instance capacity.
Plugins supply separate path segments and query pairs, never an origin or
credentials. The transport rechecks manually constructed plans, confines
requests beneath the configured directory, and limits encoded target size
before allocating oversized escaped components.

HTTPS verifies certificates and server identity using platform roots or an
explicit nonempty PEM trust bundle with no platform fallback. Clear HTTP
requires explicit opt-in and a numeric loopback address. `localhost` is not
accepted for this exception; compatibility profiles using that spelling need
review before migration. Invalid trust material fails during construction.

The client performs one GET without automatic retries, redirects, proxies,
cookies or decompression. TLS key logging is disabled. Framing/routing headers
cannot be supplied through fixed headers. Error messages omit source URLs,
headers and bodies. Status and bounded response metadata remain available to
future host retry/authentication policy. Entity bytes reach the decoder without
text conversion or JSON reserialization. Unsupported content encoding fails.

Admission has no waiting queue. Cancellation releases capacity. A total async
deadline covers request and body acquisition; response body and retained header
bytes have separate budgets. These are application retention limits, not a
hard bound on all TLS/parser allocations or process RSS. Blocking platform
operations and deployment soak behavior still need qualification.

### Verification and remaining integration

Windows fixtures exercise target confinement, encoded components, unchanged
bytes, metadata, status handling, no redirect/retry, body/header limits,
timeouts, capacity and cancellation. TLS fixtures reject unknown roots and
wrong hostnames, and accept explicitly trusted matching certificates.
`KYUBI_TEST_PLUGIN_PYTHON` selects the Python interpreter for TLS and real
openMAINT plugin tests; without it those process cases return without running.
The scoped gate sets it explicitly.

A native GET followed by the real pure openMAINT decoder matches the legacy
submission bytes, identity hashes, profile attribution and cursor using local
fixtures. Proxy traps and an SSLKEYLOGFILE check cover accidental environment
inheritance. Fixture keys are public test material; no OS trust is installed.

Next compose secret provisioning, source activation, scheduling and explicit
retry policy with durable delivery/checkpoints. Prove pending outbox migration
before switching the TUI. Align HTTP response budgets with plugin frame budgets:
hexadecimal body/profile encoding increases RPC size, and rejection must never
advance a checkpoint. Live source behavior, Raspberry Pi execution and sustained
resource/security qualification remain separate gates. Mutations continue to
belong to the audited command path.


---

## Native retained-page delivery

The native host now has an authenticated observation sender and a blocking
page-recovery action, in addition to the v1 storage adapter. These remain
library/application primitives; source traversal, scheduled instance supervision
and the generic connection wizard are not switched on by this slice.

`IngressSender` can only address explicit numeric-loopback ingress and the
existing v1 observation route. The host resolves its credential, separately
from source/plugin credentials. It sends original retained bytes, accepts only
the existing new/duplicate receipt statuses, validates identity/content and
sealed reference/hash, and performs no automatic retries. It confers no PLC or
business-system write permission. Remote ingress is not supported here.

GET and host-only POST reuse the same bounded HTTP response, connection, trust,
timeout, cancellation and pool mechanisms. Plugin plans remain GET-only. Route,
receipt status and credential vocabulary are shared with the listener rather
than independently drifting. Headers, bodies and credentials are not in Debug
or failure messages.

`recover_page` runs on a supervised blocking host worker using an injected
trusted sender. It sends pending bytes, stores exact validated receipts and
advances the cursor only after the whole page is accepted. It neither polls nor
spawns detached tasks. The caller must complete recovery before requesting a
new source page. On any error, stop that traversal; preserve/reopen state and
inspect it before retry. In-flight cancellation, transport loss and malformed
success replies remain uncertain. Known refusals/conflicts retain the page too.

### Acceptance and scope

The native Windows end-to-end test stages a disposable page, sends it through
the existing ingress and sole WAL writer, deliberately leaves its reply
unpersisted, reopens the outbox, and resends. Dedupe returns the original sealed
RecordRef/hash; page completion advances its cursor. A detached WalReader
independently checks that one observation exists and verifies its identity,
payload, sequence and envelope hash. The preceding WAL test still proves no
receipt before sync and duplicate recovery after WAL reopen.

Library tests cover exact authenticated request bytes, new/duplicate replies,
wrong/malformed receipts, conflict/authentication/redirect refusal, lost replies,
pre-cancellation, in-flight cancellation/admission release, partial-page restart,
and cancellation after a remote reply but before its local acknowledgement.
These exercise local fixtures, not production CMMS execution.

No active profile, Python runner, pending real database or WAL format is changed.
No user-facing screen is changed in this pass; its TUI gate is not applicable to
this supporting action. The larger operator workflow remains unfinished until
the shared wizard can test, review, activate, reopen and actually collect from
independent generic and vendor connections with visible lifecycle state.

Review gates: private main/origin and user-owned script preservation; inward
adapter dependencies; reuse of existing HTTP/receipt/store/WAL mechanisms;
fixed protocol vocabulary separated from injected budgets; no independent WAL
writer, implicit retry, cursor advance on failure or secret logging. See the
verification roadmap for platform, hardware, soak and
regulated deployment limits.

Validation on 2026-11-05: Windows scoped formatting/Clippy, all ingress-adapter
tests, focused sole-writer tests, 11 architecture tests, native build and CLI
help smoke passed. Unprivileged Docker Linux x86-64 scoped checks passed with
the final delivery/cancellation tests. An earlier Linux run exceeded the
unchanged five-second deadline for the legacy Python reference subprocess,
before constructing the changed native transport; the full rerun did not
reproduce it. No production/test deadline was relaxed. Record reference-startup
timing under load as a remaining test-harness qualification concern rather than
claiming that one successful rerun proves absence of flakiness. These tests do
not establish Linux real-disk WAL power-loss behavior, macOS/ARM64/Pi support,
production authentication or a completed generic wizard.


---

## Native business delivery and recovery

Status: receipt validation, native v1 SQLite outbox storage and
retained-page delivery plus
generic JSON/shared traversal implemented; live
instance/runtime composition remains planned. The active Python runner and its database
format are unchanged. This document tracks the migration required by ADR 0029.

### Implemented acknowledgement boundary

`kyubi-ingest-json::receipt::AcceptedReceipt` decodes the existing v1 durable
receipt against an exact retained identity/content key and an explicit byte
budget. It rejects duplicate/missing/unknown fields, unsupported versions,
non-durable replies, invalid lowercase hashes, non-raw log references and zero
sequence IDs. Repeated acknowledgements must preserve the original RecordRef
and envelope hash. Receipt errors omit source bodies and credentials.

The wire receipt has no duplicate flag; the decoder does not invent one.
Validation is not a durability attestation. Only a trusted authenticated ingress
reply may enter this boundary; plugin output cannot acknowledge a submission.
The decoder changes neither pending state nor a checkpoint and is not yet
wired into the active runner.

Focused tests include a disposable existing Python SQLite outbox: stage a page,
close/reopen before ACK, accept the same native-validated receipt, close/reopen
before finish, verify the checkpoint has not advanced, repeat the unchanged ACK,
finish, and reopen to verify cursor advancement. The process case requires
`KYUBI_TEST_PLUGIN_PYTHON`; the scoped Windows gate sets it explicitly. This is
receipt-format/recovery interoperability, not proof that Rust opens or migrates
the SQLite database.

### Remaining implementation order

1. Native persistent page storage now retains the existing format and owner
   fencing; see [ADR 0032](adr/0032-native-business-outbox.md). Continue qualification
   before switching an active instance. Never discard pending entries to make
   migration succeed.
2. Native retained-page recovery and authenticated ingress sending are now
   implemented and exercised through the sole WAL writer. Require the composed
   runtime to recover before polling. Lost replies/cancellation retain state;
   content conflicts never trigger automatic retries.
3. Shared bounded traversal now bridges both native JSON and language-plugin
   decoded pages into the same retention/recovery action. Compose it into live
   instances with endpoint/auth/trust settings, aligned HTTP/RPC/outbox budgets,
   ownership, health and cancellation. Keep all WAL writes behind the sole writer.
4. Prove Python-to-Rust and Rust-to-Python recovery of pending/partially ACKed
   pages with immutable byte/hash/cursor known answers, competing owners,
   interrupted transactions, lost ACKs and duplicate ingress receipts. Switch
   TUI composition only after those checks pass.

No new write-back, remote service or public listener is enabled by this work.

### Native storage acceptance

Validated locally on Windows x64 and unprivileged Docker Linux x86-64 with
Rust 1.99.1: formatting, affected Clippy with warnings denied and focused tests
passed. The native architecture suite passed all 11 tests. Cargo's normal test
command could not republish `kyubi.exe` because the operator's TUI was running;
the newly compiled architecture test executable was run directly instead. Its
first metadata download attempt lacked network access; rerunning with access
passed. The operator's executable/process and live databases were left intact.

Review gates: private main/origin and local edit ownership PASS; inward adapter
dependencies and reuse of existing decoders/filesystem PASS; exact state/receipt
and concurrent-owner compatibility PASS; explicit resource budgets/redacted
errors PASS; scoped verification/document links PASS. Operator UI/activation is
NOT APPLICABLE to this storage-only slice, and remains unfinished in the larger
wizard workflow. No claim of a fully manual repository/security audit is made.

Disposable native tests exercise exact wire-byte recovery before ACK, recovery
after ACK but before cursor commit, repeated unchanged ACK and changed-evidence
refusal, empty-page completion, stale staging, duplicate scan/byte budgets,
unrelated CRM identities, invalid binding/corrupted retained content, and SQLite
full-database rollback without partial page or cursor advancement. Child-process
exits after committed staging/ACK prove OS release of ownership without Rust
destructors. These are process-exit tests, not power-cut qualification.

With `KYUBI_TEST_PLUGIN_PYTHON` set, the native tests require actual subprocess
proof of Python-to-Rust and Rust-to-Python pending/ACKed recovery, exact bytes,
unchanged receipt encoding, and owner fencing in both directions. Without that
setting the interoperability case reports that it was not configured. Use the
[Linux runner](platform-checks.md) or explicitly set the native Python path.

The storage adapter itself does not poll or send HTTP. The shared delivery
action supplies the sender/recovery loop; the next application slice must
compose source polling after recovery and retain ambiguous sends for reconciliation.
The wizard must consume that complete
application action rather than advertising this storage primitive as a running
connection. GMP/CFR, physical storage/power loss, soaks and other platform claims
remain on the verification track.


---

## Generic JSON snapshots and native traversal

Status: decoder and shared traversal action implemented; not yet registered in
the TUI or composed as a scheduled business instance. This is the generic source
capability needed by the second working connection workflow, not a finished wizard.

`JsonSnapshot` accepts reviewed RFC 6901 selectors for the records container and
the identity field inside each entity. The container may be one object or an
array, at the root or nested. Identities must be strings or integers; floats,
missing/null identities, duplicate keys and contradictory occurrences of the
same identity are refused. Empty arrays are healthy empty snapshots.

Each entity's exact JSON slice is kept, including whitespace, numeric spelling
and unknown/custom fields. The decoder borrows raw slices using serde_json's
existing `raw_value` feature; no new parser dependency/version is introduced.
It reuses the existing pointer parser and page/submission/content validation.
External IDs are scoped by dataset/instance/kind. Snapshot revisions hash exact
payload bytes: changing formatting can therefore produce a new observation.
No deletion, complete change history, pagination or asset relationship is inferred.
The host must bind the full reviewed source profile, including selectors, in its
configuration digest and supply explicit body/entity/depth budgets.

`Submission::encode` prepares validated wire bytes before staging; it must never
be used to reconstruct an already retained request. `RetainedPage::from_decoded`
gives native and language-plugin decoders the same bounded staging boundary.
The outbox stores those bodies once and all recovery resends their original bytes.

`traverse` recovers pending delivery before reading from the accepted checkpoint,
then stages and acknowledges a whole page before asking for another. It rejects
repeated cursors and explicit page/byte budget exhaustion, and propagates source,
delivery and cancellation errors without starting a fresh poll. Recovering a final
retained page finishes that traversal without accidentally starting it over.
It runs on the supervised blocking host worker using bounded acquisition and
trusted delivery callbacks; there is no new service, runtime, thread or retry loop.

### Acceptance

Generic purchase-order/contact-style fixtures use different record/identity
selectors, nested/custom fields and exact whitespace/numeric payload evidence.
They exercise the real native SQLite store and traversal action. The existing
real Python vendor-plugin/native GET compatibility fixture also feeds its decoded
page through that same store/action, retaining its opaque continuation. Receipt
callbacks in those conformance tests are synthetic; actual authenticated sending
and detached WAL readback have their separate native delivery test.

Failure tests cover ambiguous JSON/identities, unsupported shapes, byte/entity
limits, final-page restart, delivery failure before source reads and cursor cycles
before staging. A page budget stops at the last accepted cursor; it does not
reset the cursor or silently start a new traversal.

Review gates: private main/origin and local edit ownership; adapter-owned JSON
selection, existing shared pointer/receipt/store mechanisms, no protocol imports
in core and no changed WAL/outbox encoding. UI/activation qualification is not
applicable to this supporting library slice and remains open for the wizard.
No live source, demo database, pending outbox or configuration authority changes.

Validated 2026-11-05 with pinned Rust 1.99.1: scoped Windows formatting/Clippy
and all ingress-adapter tests passed with Python interoperability enabled;
sole-writer/detached-readback tests, native build and CLI help passed. The scoped
unprivileged Linux x86-64 gate also passed with both decoder consumers enabled.
Other platforms, running-instance activation and the wizard remain unverified.

The next composition must combine endpoint/authentication/trust declarations,
this decoder or a language-plugin decoder, instance ownership, worker health,
reviewed persistence, lifecycle supervision and the existing generic setup UI.
Do not expose an Add connection success state until reopen and actual collection
are verified; label snapshot/history and unsupported capabilities explicitly.


---

## Configurable JSON flows

Kyubi keeps two connection choices: generic endpoints configured without plugin
code, and vendor plugins for specialized protocols, schemas or SDKs. Both use
the same Rust host. HTTP listeners/polling, plugin hosting, delivery migration,
flow activation and TUI editing are still being built.

### Implemented first slice

`kyubi-ingest-json::mapping::JsonMapping` compiles a pure version-one projection.
It has no HTTP calls, scripting, credential access, scheduling or WAL writer.
The host can reuse it for reviewed inbound projections and outbound formatting.
It does not itself enforce sealed-source provenance or activate a flow.

```json
{
  "version": 1,
  "fields": [
    {"from": "/customer/number", "to": "/identity/id", "required": true, "kind": "string"},
    {"from": "/lines/0/quantity", "to": "/quantity", "required": true, "kind": "number"},
    {"from": "/description", "to": "/details/description", "required": false, "kind": "string"}
  ]
}
```

Input paths are JSON pointers: an empty pointer selects the whole document;
`~0` means a literal tilde and `~1` a literal slash. Array selection is supported
on input. Output pointers build nested objects; array construction is not yet
supported. Output root replacement and overlapping destinations are refused.

Kinds are any, string, number, boolean, object, array and null. Missing required
values fail the projection; missing optional values are omitted. Explicit null
is present and must satisfy its declared kind. There are no implicit string /
number conversions. Duplicate keys, including inside nested objects, are refused.

Deployment composition supplies nonzero document-byte, rule-count and path-depth
budgets. Document bytes are also capped by the existing business payload ceiling.
Repeated selections are charged before copying values; final output serialization
is bounded as well. Diagnostics do not echo source fields or credentials.

Integer values retain signed/unsigned 64-bit precision. Decimal numbers currently
use serde_json's floating representation; exact-decimal transformation is not
qualified. Submitted source bytes remain unchanged. Projection output is a
derived document, not replacement source evidence or a new authoritative revision.

The compiled mapping exposes SHA-256 of its exact configuration bytes. This
identifies the mapping revision, not an authorization capability. Future flow
activation must also bind limits, connection/plugin revisions and reviewed
identity/ontology mappings. Inbound identity extraction is a separate pending
contract; it must preserve the original submitted payload and revision semantics.

Publishing transformed JSON does not authorize a business mutation. Work-order
and other business actions still require the audited command path, independent
approval, resource ownership, expiry and normal-source readback.


---

## Business schema discovery and reviewed field mapping

Status: planned, 2026-11-05. Applies to CMMS, CRM, ERP and generic business
endpoints. This is an accepted product workflow, not a shipped capability.
It extends [ADR 0029](adr/0029-business-connector-platform.md) and the existing
model/ontology mapping boundary; it does not replace native delivery migration.

### Operator workflow

1. Select a connection and resource, then discover its schema using read-only
   credentials. Show standard/custom fields, machine identifiers, display labels,
   types, required/read-only flags and exposed constraints. Mark unavailable
   metadata as unknown; absence of a restriction is not permission to write.
2. Select fields and preview representative values with sensitive values
   protected. Preserve the existing submitted source payload in sealed evidence,
   including unmapped fields; do not claim preservation of original HTTP wire
   bytes when a plugin extracts/canonicalizes entities.
3. Propose mappings into the Kyubi model and, separately, ontology concepts.
   Show source field, destination, type conversion, units where applicable,
   missing/null behavior and validation errors. Labels alone cannot establish
   equivalence. Keep “In Calibration” distinct from “Calibrated Equipment” until
   their meanings are reviewed. Discovery never automatically changes ontology.
4. Review and activate an immutable mapping revision against the expected active
   revision and schema digest. Record actor, old/new revisions and activation
   outcome using the existing configuration audit design. Reject stale edits;
   failed activation leaves the previous valid revision intact. Show progress,
   cancellation, empty results, capability limits and actionable failures.
5. Refresh schema on configured discovery schedules or operator request. Compare
   revisions and show added, renamed, removed and type/constraint-changed fields.
   Preserve evidence collection where safe. Block affected incompatible derived
   mappings and writes pending review; retain the last valid revision for audit
   and replay. Do not silently cast, drop fields or approve schema changes.
6. Where supported, enter a proposed business action separately from mapping.
   Recheck current schema, source preconditions, permissions, policy, ownership
   and expiry before dispatch. Require separate approval, durable audit and
   normal-source independent readback. Preserve duplicate/ambiguous-outcome
   handling. Source-required signatures/workflows must be enforced through a
   qualified adapter capability; unsupported requirements disable that action.

Mappings and schema snapshots are scoped by connection instance and resource,
then stable field identifier. Preserve source IDs; use a declared path/name
identity only when the source has no stable field ID. Such a rename requires
explicit reconciliation, never an automatic identity guess. Record schema
provenance/digest and mapping revision alongside derived results without
rewriting existing source revisions, WAL records or outbox entries.

### Boundaries and implementation slices

Rust owns bounded discovery orchestration, versioned metadata validation,
revision comparisons, mapping activation, policy and audit. Vendor plugins
translate source metadata and declare supported discovery/write capabilities;
they neither approve mappings nor write the WAL. Generic endpoints can use an
operator-supplied schema when introspection is unavailable. Sampling JSON is a
proposal with uncertainty, not an authoritative schema or write permission.
Keep application actions shared by TUI, CLI and future web UI; no new service
or dependency is required by this plan.

| Slice | Reuse and smallest deliverable | Acceptance test |
|---|---|---|
| Schema contract | Extend the versioned plugin capability boundary with bounded, connection/resource-scoped field metadata and explicit unknown/unsupported states. | Two disposable vendor fixtures and one declared generic schema normalize through the same Rust contract; oversized/duplicate metadata fails without activation. |
| Reviewed mapping | Reuse bounded JSON projection, model/ontology proposals and configuration revision/audit mechanisms. Add a field-selection preview before activation. | Two instances have the same label but different field IDs/types; mappings remain isolated. Unmapped source bytes survive; missing/null/type failures are visible. Concurrent edits reject the stale revision. |
| Drift handling | Add schema snapshots/digests and affected-mapping comparison without altering historical evidence. | Rename with stable ID preserves identity; removal/type change blocks affected mappings and writes. Unknown-ID rename requires reconciliation. Unrelated collection continues and restart preserves decisions. |
| Protected actions | Reuse business command ledger, worker supervision and WAL evidence resolution; qualify vendor mutation and signature semantics. | A disposable action passes separate approval and independent readback. Read-only/signature-required unsupported actions fail closed; stale edits, duplicate dispatch and ambiguous outcomes retain existing protections. |

Build schema discovery after native durable delivery/checkpoint compatibility,
then mapping/setup and drift handling. Complete the protected-action integration
as part of audited CMMS write-back before claiming support for custom-field
writes. This workflow does not authorize production writes or creating/deleting
custom fields in a source application.


---

## Business relationships, issue knowledge and document provenance

Accepted requirements, not a claim of implemented navigation or storage.

The common Business workspace must support any declared business adapter.
Connection/resource grouping, readable searchable columns, all captured standard
and custom fields, relationships, freshness and supported actions are shared
presentation. Adapter metadata and reviewed mappings supply labels/semantics;
neither CMMS nor openMAINT owns the screen. Connection health, business status
and observation freshness remain separate. Unknown/not supplied/not measured
must be explicit. Ordinary views use details/tables/trees, not raw JSON.

### Identities and evidence

Link scoped external business identities to stable Kyubi assets through reviewed
relationships. A ticket can concern an asset without any triggering reading.
A telemetry-triggered ticket additionally references its exact event, WAL range,
source/config revision and detection rule/version. Never replace historical
evidence with the latest reading or match assets automatically by display name.

Model: actual assets, source signals, records, event instances and their links.
Ontology: meaning and allowed relationship types, equipment/issue classifications,
symptoms and relevant measurements. Known issue definitions belong in a versioned
catalogue; a particular occurrence retains its evidence and suspected/confirmed/
ruled-out state. High vibration alone does not confirm bearing wear. Suggestions
from rules or future ML remain distinct from approved mappings and diagnoses.

### Manuals and paper trails

Reference manuals, SOPs, drawings, calibration certificates and service reports
from an existing document system or a separately configured document store.
Keep stable source/document IDs, exact revision/content hash, title, media type,
page/section anchors, approval status and effective dates where available.
Record which revision supported a decision; a newer manual must not silently
retarget old evidence. Links must be access-checked; local paths and URLs are
not permission to execute content, bypass access control or trust instructions.

Ontology defines predicates such as concerns-asset, supported-by-evidence,
described-by-document and governed-by-procedure. Model records instantiate them.
The WAL records original observations and review/action provenance; documents
and searchable derived relationships need not be embedded wholesale into it.
Search/ML suggestions are not approved procedures. No regulatory-compliance claim
follows from document linking or local receipts.

### Smallest useful slices and acceptance

1. Source-declared business presentation: two incompatible business fixtures show
   scoped identity, status, all captured/custom fields and explicit missing data
   in the same UI, with loading, empty, error and long-record scrolling checks.
2. Reviewed asset links: link a business record to an asset with signals; navigate
   both directions. Reject ambiguous/cross-site identities and stale edits;
   unlinked data remains visible. Existing raw observations remain unchanged.
3. Event evidence and known issues: retain exact reading/rule references and a
   reviewed issue classification; reproduce the evidence after newer readings,
   source revisions and an application restart. Test ruled-out/retracted links.
4. Document references: link one exact manual section and one service report;
   retain old revision/hash, show unavailable/revoked access honestly, and audit
   changes without exposing credentials or silently substituting new content.

Start with shared ports and the existing scoped identities, RecordRef and review
transactions. Do not add a graph database, document service, vector store or ML
dependency merely to draw relationships. Select physical indexes/storage only
when query volume, offline needs and access requirements justify them.
