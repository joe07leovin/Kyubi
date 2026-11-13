# Send sealed evidence to MySQL

This destination is like a signed delivery receipt: Kyubi keeps the original envelope
and advances only when the receiver confirms it. Reconnecting sends the same key,
so a lost receipt does not need a second stored row.

## Try it

From the repository root, with Python 3.11+, the pinned Rust toolchain and the build
prerequisites installed, run (use `python` instead of `python3` on Windows):

```text
python3 tools/build_setup.py -- cargo build --locked -p native-mysql
python3 crates/kyubi-sql-sink/tests/probe.py --loopback target/debug/native-mysql connectors/native-mysql/simulate.py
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
python3 tools/build_setup.py -- cargo test --locked -p native-mysql
```

The shared WAL suite requires trusted local disk. Overlay and memory filesystems
are deliberately refused; do not weaken that storage check.

## Connect a real destination

MySQL 8.4.x is declared. The table uses InnoDB transactions, a binary ASCII composite key and exact hexadecimal evidence. An identical replay is accepted; different evidence under the same key is refused. MariaDB is not declared.

Build the binary, generate its inventory with `--package-manifest <artifact-name>
<sha256> <length>`, then use `kyubi adapters review` and `install --trust-code`.
Use `kyubi connections template`, complete its typed settings, and follow the normal
review/test/apply workflow. SQL table names are unqualified ASCII identifiers;
creation requires DDL permission. Credentials remain `env:NAME` references. Resolve
values only through the host credential flow. TLS is verified by default for SQL;
explicit plaintext mode is only for an isolated fixture. HTTP endpoints should use
HTTPS in production; redirects are never followed.

The pinned real-server smoke case is `native-mysql-server` in this package's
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
