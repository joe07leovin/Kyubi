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

Operations are describe, plan_read and decode_page. The latter two currently
have a correlated JSON payload envelope; typed vendor read-plan/page schemas
and their domain validation remain pending. A returned plan must not be sent to
HTTP merely because this framing layer accepted it. The Rust transport must
separately enforce allowed origins, read methods, credential scope and limits.
Existing business submission bytes/revisions remain the compatibility contract
when page decoding is implemented; preserve payload bytes rather than silently
reserializing source entities in a new language.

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

Next implement typed read plans and page results, extract openMAINT's pure vendor
planning/decoding behind this contract, add the native bounded HTTP host and
checkpoint/outbox migration proof, then switch the TUI. Business mutation remains
on the separate audited execution path.
