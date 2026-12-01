# Read-only plugin process contract

The first Rust host slice is implemented in `kyubi-ingest-json::plugin_host`.
Any installed executable can implement the JSON exchange, including Rust,
Python, Java or C#. A stdlib-only Python fixture verifies cross-language behavior
on Windows. Java/C# packaging is not yet qualified. This does not replace the
existing Python openMAINT runner or migrate its profiles/outbox/checkpoints.

## Version one envelope

Each invocation receives one UTF-8 JSON request on stdin, followed by EOF. It
returns one complete JSON reply on stdout and exits successfully. Protocol logs
must not appear on stdout. Unknown fields and duplicate keys, including nested
result fields, are refused.

```json
{"version":1,"request_id":"probe-1","operation":"describe","params":{}}
```

```json
{"version":1,"request_id":"probe-1","operation":"describe","result":{"plugin_id":"example-vendor","plugin_version":"1","capabilities":["plan_read","decode_page"]}}
```

The reply must match both request ID and operation. IDs use the existing bounded
business identity rules. Discovery requires a bounded plugin ID/version and a
nonempty list of distinct read capabilities. Describe is not itself listed as a
read capability. There are no mutation verbs and no advertised capability grants
permission to access a source or execute a command.

Operations are describe, plan_read and decode_page. Typed read-plan/page results
are validated by the Rust host. A returned plan must not be sent to HTTP merely
because this contract accepted it. The Rust transport must separately enforce
allowed origins, qualified read resources, credential scope and limits.
Existing business submission bytes/revisions remain the compatibility contract
when page decoding is implemented; preserve payload bytes rather than silently
reserializing source entities in a new language.

## Typed read results

The result of plan_read contains separately encoded path/query components:

```json
{"path":["processes","CorrectiveMaint","instances"],"query":[{"name":"start","value":"0"}]}
```

There is no URL, method, header, credential or request-body field. Unknown fields
are refused. Path segments cannot be empty, dot/dot-dot, pre-escaped, or contain
separators, scheme/query/fragment delimiters or controls. Query names are distinct
bounded business identities; values have deployment byte bounds and no controls.
The HTTP host must append/encode each component using its URI implementation and
preserve the configured base origin/path; never concatenate a returned URL.
Typed results alone do not prove that a vendor GET endpoint is side-effect-free.

The result of decode_page is:

```json
{"submissions":[],"next_token":null}
```

Each entry uses the existing [business submission wire contract](business-ingest-contract.md).
Rust validates payload/revision hashes and the exact configured scope, instance,
resource kind and profile digest. Aggregate payload bytes, record count and opaque
continuation bytes are deployment-bounded; the existing core page gate also
enforces its entry ceiling and rejects conflicting revision/content identities.
Exact duplicate submissions still require original durable receipts downstream.
An empty page is allowed. Null or omitted next_token terminates traversal;
non-null tokens must be nonempty, within budget and free of control characters.

The host returns typed data, never a delivery receipt. Decoding does not append
to the WAL or advance a checkpoint. The Rust delivery runtime must seal/ack all
entries before committing a page cursor and detect repeated traversal tokens.
The existing Python runner continues to own its current outbox until migration
and recovery compatibility are implemented and proven.

## Rust supervision

Trusted deployment composition supplies an absolute installed executable, fixed
arguments, explicit environment entries, invocation timeout, request/reply byte
budgets and maximum in-flight calls. Requests never supply executable arguments.
There is no shell expansion. Windows child consoles are hidden.

Ambient environment variables are cleared. Windows SystemRoot is retained unless
explicitly supplied. This is not a complete secret-reference broker: deployment
composition must pass only the environment a plugin is permitted to receive.
Stderr is discarded and diagnostics do not echo input, stdout or stderr.

Serialization and output reads are bounded by deployment budgets and the existing
business wire ceiling. Request writing, response reading and child exit run
concurrently under one invocation timeout. Capacity exhaustion returns Busy
without an unbounded queue. Timeout, I/O failure, oversized output and cancellation
start termination; the immediate child retains its admission slot until reaped.
Keep the Tokio runtime alive to complete cleanup. No operation is automatically
retried and there is no plugin-owned WAL writer or checkpoint advancement here.

Installed plugins are trusted executable code. This is process supervision, not
an OS sandbox, network firewall or process-tree containment mechanism. Stronger
isolation requires deployment support before accepting untrusted plugins.

## Current evidence and next slice

Pure Rust tests cover wire bytes, version/correlation, duplicate/unknown fields,
capabilities and configured bounds. The Windows process gate sets an absolute
`KYUBI_TEST_PLUGIN_PYTHON` path and runs the Python fixture through the real host;
it tests Unicode/large integer exchange, cleared ambient credentials, capacity,
timeout, excess output, nonzero exit and cancellation. Rust-only builds require
no Python; without that test setting the process conformance cases are not run.

Typed result tests cover path/query limits, source/profile binding, existing
source bytes and identity hashes, page conflicts and aggregate budgets. The
Python fixture also exchanges a typed plan and an existing business submission
through the real process host without changing its payload or identity.

openMAINT's pure vendor planning/decoding is now exposed through
`kyubi_openmaint.host`, with the compatibility runner sharing those functions.
Its plan_read parameters are profile_hex (the unchanged profile file bytes as
lowercase hex), expected_profile_digest (the existing canonical profile digest),
and token (null or the existing opaque continuation). decode_page adds
response_hex, containing the separately acquired HTTP body bytes. Describe needs
no profile or credentials. Unexpected parameters and stale profile digests fail.
The new entry rejects duplicate JSON keys in supplied HTTP bodies and non-JSON
constants. The existing session environment reference is validated as profile
metadata but no session value is resolved by this entry point.

The Rust host's real openMAINT-process fixture verifies profile attribution,
source payload bytes, identity/content hashes and page continuation against
fixtures captured before extraction. This proves pure vendor compatibility,
not native HTTP, live write-back or migration of pending outbox state. A source
checkout reports plugin_version as checkout when installed package metadata is
unavailable; discovery is informational, not package attestation.

The [native bounded HTTP read primitive](business-ingest-contract.md) now has a real
GET-to-plugin compatibility fixture. Next compose durable delivery and prove
checkpoint/outbox migration, then switch the TUI. Business mutation remains
on the separate audited execution path.
