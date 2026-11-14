# Telegraf HTTP input

An installed, read-only source for Influx line protocol posted to `/write` and
`/api/v2/write`. The HTTP listener, bounded queue and source lifecycle live once in
`kyubi-push-source`; this package owns the line-protocol interpretation. It reuses
InfluxData's MIT/Apache-2.0 `influxdb-line-protocol` parser rather than a copied SDK.

Public format/path references:

- [InfluxDB v1 write API](https://docs.influxdata.com/influxdb/v1/tools/api/#write-http-endpoint)
- [InfluxDB v2 write API](https://docs.influxdata.com/influxdb/v2/api/v2/#operation/PostWrite)
- [Line protocol syntax](https://docs.influxdata.com/influxdb/v2/reference/syntax/line-protocol/)
- [Telegraf 1.32.3 InfluxDB output](https://github.com/influxdata/telegraf/blob/v1.32.3/plugins/outputs/influxdb/README.md)
- [Telegraf 1.32.3 InfluxDB v2 output](https://github.com/influxdata/telegraf/blob/v1.32.3/plugins/outputs/influxdb_v2/README.md)

Setup declares `listen`, a host-resolved `env:NAME` token reference, and a JSON
array of `{measurement,tags,field}` selectors. Each complete selector becomes the
unambiguous channel address `[measurement,{sorted tags},field]`. Browse lists
these declared addresses without starting another listener. Every supplied field
must match a selected point; an unselected field is explicitly refused with its
line number. The fixed source selection cannot silently add new channels.

Plain and gzip bodies are accepted. Signed/unsigned integers, finite floats,
booleans, escaped strings and tag sets retain their type and original line. Each
field has its own reading; payloads include measurement, every tag, field,
value/type, full nanosecond timestamp, precision, request routing labels and exact
source line. Source time is also exposed in milliseconds; the nanoseconds remain
in the payload. Missing time/quality remains absent. No receipt clock or quality
is invented. Comments/blank lines contain no readings.

Timestamp precision supports `ns/n`, `us/u`, `ms`, `s`, `m` and `h`, with checked
signed nanosecond conversion. Query parameters `db`, `rp`, `org`, `bucket` and
`consistency` are retained as routing labels; duplicate/unknown parameters are
refused. A bad line gets a numbered fixed cause while its valid siblings remain
queued. Invalid UTF-8, duplicate tags/fields, invalid values and overflow have
explicit causes. A partially valid request returns HTTP 400 **after** the host
has taken all valid siblings. A completely malformed request is refused. Limits
are explicit in policy.toml: body/decompressed bytes, sample bytes/count, queued
bytes/count, sockets and deadlines. Admission or response-budget failure never
silently removes a pending reading.

Authentication accepts `Authorization: Token ...` (Telegraf v2) or `Bearer ...`.
The token value crosses only the private credential-aware source-v4 Open.
Production defaults require the reference. An explicit unauthenticated fixture
mode is restricted to loopback binds. HTTP outside loopback belongs behind a
trusted TLS reverse proxy; the adapter does not terminate TLS or change a device.
No database management/query API, `/ping`, UDP, authentication in query strings,
traps, sender release negotiation or control operation is implemented. For the
v1 output set `skip_database_creation = true`. No sender version is fabricated.

Delivery policy: **may repeat after a crash, never skips**. HTTP 204 is deferred
until the host asks for the next valid Read after **all** offered observations in
that request. Queue insertion, an offered Read, Close, EOF and StopIntake alone
never produce success. A pending deadline/capacity failure returns 503; retain
and retry the exact input. Unconfirmed data remains queued while the listener
lives. After its crash the sender retries; SHA-256 identities derived from the
original line, full point and precision make repeats byte-identical and
recognisable. No deduplication of distinct legitimate observations is invented.
The sender must retain/retry unconfirmed data. Contract gap: the source contract
has no "sealed through" acknowledgement. The agreed next-Read handoff cannot
prove WAL sealing or exactly-once delivery; no engine/storage guard is changed.

smoke.toml has a loopback producer and a second case using pinned
`telegraf:1.32.3-alpine`, its real `outputs.influxdb_v2` gzip writer and a static
`inputs.file` metric. Its owned TCP/stdin bridge forwards bytes unchanged into a
loopback-only listener, including HTTP response timing; it needs no host
networking or public unauthenticated socket. Fixture credentials are supplied by
the case/helper, with no hand-set variables. The actual native probe separately
exercises required-token authentication, both paths, malformed siblings, bounds,
Close/EOF, retry and drain. Shared installed qualification calls the existing
`install_native` and `qualify_cases` without another factory or WAL exercise.

See [the tutorial](../../docs/tutorials/adapter-native-telegraf-in.md).

After the first delivered batch, silence longer than `expected_interval_ms` reports one loss. The host shows a gap per selected point, still down while quiet, and recovered on the next delivery. The default comes from `policy.toml`. Send-on-change sources can set `expected_interval_ms = "0"`; authenticated `GET /status` then reports `silence_detection: disabled`. No loss is inferred before the first delivery.
