# JSON HTTP input

An installed, read-only source accepting JSON POSTs on `/push`. Setup declares a
numeric `listen` address, a host-resolved `env:NAME` token reference, selected point
names and RFC 6901 JSON pointers for `name`, `value`, `time` and `quality`. The
listener, authentication, bounded gzip/plain body admission, queue and next-Read
handoff are shared with the Telegraf source in `kyubi-push-source`; JSON pointer
mapping stays in this package.

A JSON object is one observation; a root array contains independent observations.
Name must be a nonempty string matching a selected point. Value can be any JSON
value, including null, objects and exact large numbers. Optional time is signed
integer Unix milliseconds; optional quality is 1 (good), 2 (uncertain), 3 (bad).
Empty time/quality pointers disable extraction. Missing/null time or quality
stays absent. Unknown fields and the exact original record text remain in the
reading; no context, clock or quality is invented. Malformed records have
numbered fixed causes, while valid siblings remain queued. Invalid JSON syntax
refuses the whole document. Browse lists configured names and does not bind
another listener.

The default mapping is `/name`, `/value`, `/time_ms`, `/quality`. Pointer escaping
`~0` and `~1` is supported and invalid escapes are refused during setup. Reference:
[RFC 6901](https://www.rfc-editor.org/rfc/rfc6901). JSON is decoded by serde_json;
HTTP by axum/hyper; gzip by flate2. No parallel HTTP parser or vendor SDK is copied.

`Authorization: Bearer ...` is required by default. The token comes only from a
reference, resolved by the host into private source-v4 Open. An explicit fixture
mode without authentication permits loopback binds only. Use a trusted TLS
reverse proxy for HTTP outside loopback. There is no CORS/browser API, arbitrary
routing, database query, device command or TLS termination. No sender release is
inferred from headers. Unknown paths, methods, encodings and query parameters
have explicit refusals.

policy.toml bounds compressed/decompressed body bytes, JSON depth, record bytes,
request items, queued/offered bytes and items, live sockets and deadlines.
Oversize or malformed input is refused; capacity/handoff timeout returns 503 for
retry with the same bytes. Valid siblings of a partly refused request are handed
to the host before the HTTP 400 with numbered errors. Nothing accepted is removed
because an HTTP client cancels or a response frame cannot fit it.

Delivery policy: **may repeat after a crash, never skips**. HTTP 204 waits for the
host's next valid Read after the request's entire offered batch. It never means
only "queued". StopIntake rejects new input and drains; Close/EOF cancels pending
HTTP confirmation. The sender retains/retries unconfirmed records. SHA-256 of the
exact record supplies stable retry identity, and original bytes/time/quality are
unchanged on repeat. Contract gap: the source contract has no "sealed through"
acknowledgement. Next-Read handoff is the agreed interim policy, not proof of WAL
sealing or exactly-once delivery. No engine or WAL guard changes are included.

The loopback smoke case needs no hand exports. Its fixture explicitly selects
loopback-only unauthenticated operation; the independent native probe also
checks the required-token path, gzip/plain limits, partial refusal, Close/EOF,
exact crash replay and drain. Installed qualification uses the unchanged shared
`install_native`/`qualify_cases` path. No real external server is required.

See [the tutorial](../../docs/tutorials/adapter-native-http-in.md).

After the first delivered batch, silence longer than `expected_interval_ms` reports one loss. The host shows a gap per selected point, still down while quiet, and recovered on the next delivery. The default comes from `policy.toml`. Send-on-change sources can set `expected_interval_ms = "0"`; authenticated `GET /status` then reports `silence_detection: disabled`. No loss is inferred before the first delivery.
