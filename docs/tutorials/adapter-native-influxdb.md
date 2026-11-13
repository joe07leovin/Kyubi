# Send sealed evidence to InfluxDB v2

This destination is like a signed delivery receipt: Kyubi keeps the original envelope
and advances only when the receiver confirms it. Reconnecting sends the same key,
so a lost receipt does not need a second stored row.

## Try it

From the repository root, with Python 3.11+, the pinned Rust toolchain and the build
prerequisites installed, run (use `python` instead of `python3` on Windows):

```text
python3 tools/build_setup.py -- cargo build --locked -p native-influxdb
python3 crates/kyubi-sql-sink/tests/probe.py --loopback target/debug/native-influxdb connectors/native-influxdb/simulate.py
```

The second command owns a loopback protocol simulator, uses synthetic credentials,
sends three sealed reference envelopes, reconnects, sends them again, and reads
independent receiver receipts. It removes its own temporary files and process.
Expect an ephemeral port followed by:

```text
READY 127.0.0.1:<port>
PASS: 3 exact remote rows after reconnect/replay
```

It uses the native destination contract directly and needs no writable WAL. For the
full installed delivery/outage/replica contract, run:

```text
python3 tools/build_setup.py -- cargo test --locked -p native-influxdb
```

The shared WAL suite requires trusted local disk. Overlay and memory filesystems
are deliberately refused; do not weaken that storage check.

## Connect a real destination

Only the v2 write API and sealed-line-v1 representation are implemented. The actual application release is not announced by this exchange and is shown as not announced. Each point has the log genesis identity and position as tags, exact hexadecimal evidence as a field, and timestamp zero. Use an infinite-retention bucket: the timestamp is an idempotency coordinate, not the reading time. Real times, quality and gaps remain inside the sealed evidence. This stores evidence rather than a convenient numeric time series; cardinality grows with the log.

Build the binary, generate its inventory with `--package-manifest <artifact-name>
<sha256> <length>`, then use `kyubi adapters review` and `install --trust-code`.
Use `kyubi connections template`, complete its typed settings, and follow the normal
review/test/apply workflow. SQL table names are unqualified ASCII identifiers;
creation requires DDL permission. Credentials remain `env:NAME` references. Resolve
values only through the host credential flow. TLS is verified by default for SQL;
explicit plaintext mode is only for an isolated fixture. HTTP endpoints should use
HTTPS in production; redirects are never followed.

The pinned real-server smoke case is `native-influxdb-server` in this package's
`smoke.toml`. It creates only a randomly named, ownership-labelled container,
queries committed rows independently and removes that container and its anonymous
volumes. It is opt-in through `tools/build_setup.py --docker`; set only the fixture
references to the documented test values in `smoke-server.toml`, never production
credentials. SQL Server uses `KYUBI_SQLSERVER_USER=sa`; other SQL fixtures use
`KYUBI_DATABASE_USER=fixture`. The SQL fixture password is `Fixture-secret-123!`;
the HTTP fixture token is `fixture-secret`.

## When something goes wrong

Missing tools are named by preflight. An unsupported announced database release is
refused before table creation. An undeclared representation is refused before
connecting. SQL, authentication and transport errors return a fixed failure rather
than echoing credentials or evidence. Missing confirmations leave the position
unchanged: reconnect and replay. A webhook's successful response is meaningful only
if its receiver obeys the durable idempotency contract above.
