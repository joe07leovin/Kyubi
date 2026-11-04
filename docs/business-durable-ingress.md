# Durable business delivery: development milestone

The vendor-neutral path is now:

```text
vendor page → plugin entity encoder → bounded SQLite outbox
                                      ↓ authenticated local HTTP
                         existing selvedge run / sole raw WAL writer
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

## Enable explicitly in the existing run process

Create a policy file outside the repository:

```json
{
  "bind": "127.0.0.1:18840",
  "token_env": "SELVEDGE_BUSINESS_TOKEN",
  "sources": [{"scope": "plant-a", "instance": "cmms-1"}],
  "capacity": 10000
}
```

Set `SELVEDGE_BUSINESS_TOKEN` in both processes to the same randomly generated
32–256 character printable ASCII credential, using your normal secret mechanism.
Do not put its value in the policy, source code, shell history or audit notes.
The source API credential and ingress credential are separate secrets.

```sh
selvedge run --business-ingress /absolute/path/ingress.json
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

## Durability and recovery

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

## View and rehearse

Business records are readable through `selvedge read`, verifiable through
`selvedge verify`, and visible in F3 Inspect inside `selvedge open`, including
identity, revision, attribution, digests and a bounded exact-byte payload preview.
Business-specific Operate health, reviewed asset links and Weft projection are
not implemented by this milestone.

```sh
# From the source repository, with an already built current binary:
python3 tools/business-demo/rehearse.py --binary /absolute/path/to/selvedge
PYTHONPATH=connectors/python python3 -m unittest discover -s connectors/python/tests -v
```

The disposable loopback rehearsal proves two concurrent deliveries share one
record, partial page retention, lost receipt, a process crash/reopen, original
receipt recovery, checkpoint advancement, auth/conflict/capacity refusal, read
and chain verification. It creates no Docker environment or active demo state.
On Windows the rehearsal uses process termination for recovery; graceful signal
shutdown is additionally exercised on Unix. Native Windows/Linux execution and
power-loss/hardware qualification remain release checks.
