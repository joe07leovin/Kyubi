# Read an immutable SQL event log

This source is like an inbox with numbered envelopes: the next request retires the previous offered page. It only reads the source;
Kyubi owns sealing the observations and reporting poll failures as loss.

## Try it

From the repository root with Python 3.11+, the pinned Rust toolchain and build
prerequisites installed (use `python` instead of `python3` on Windows):

```text
python3 tools/build_setup.py -- cargo build --locked -p native-sql-in
python3 crates/kyubi-source-process/tests/source_probe.py connectors/native-sql-in/smoke.toml
```

The probe starts an owned loopback simulator, supplies only synthetic credentials,
opens the actual native process contract, and checks original source timestamps.
It terminates the processes and removes only its own disposable state.
It kills a reader after a batch, verifies exact replay after restart, requests the
next Read, kills the reader again, and checks that only the previous batch moved.
Expect:

```text
PASS: may repeat after a crash, never skips; exact row identity and source time
```

**may repeat after a crash, never skips**. The source contract has no "sealed through"
acknowledgement. The owner-approved interim rule commits a position only when the
next Read arrives. Close and EOF never advance it. This is not exactly-once delivery.
Stable identities make repeated payloads recognisable; no remote acknowledgement,
file marking or deletion is sent ahead of that position.

The first probe uses PostgreSQL. Exercise both other reused drivers too:

```text
python3 crates/kyubi-source-process/tests/source_probe.py connectors/native-sql-in/smoke.toml --case native-sql-in-mysql
python3 crates/kyubi-source-process/tests/source_probe.py connectors/native-sql-in/smoke.toml --case native-sql-in-sqlserver
```

For real input, use a SELECT-only account and an immutable append table with
`id BIGINT PRIMARY KEY`, `value` as non-null JSON text, and nullable
`source_time_ms BIGINT`. Publish contiguous positive keys from 1 in visible commit
order. Missing keys stop polling instead of being skipped; auto-increment holes
must be resolved upstream. Preserve source rows for replay. The reading contains
`identity: {table, key}` and exact `value_json` text; source time is not invented.
Only PostgreSQL 16.4, MySQL 8.4.3 and SQL Server 16.0.4165.4 are initially declared.
The three `*-server` smoke cases pin those Batch 1 container images and independently
create SELECT-only fixture accounts. SQL Server's fixture password is
`Fixture-source-123!`; the other source-reader fixtures use `fixture-secret`.
These are disposable test credentials, never production defaults.

## Installed qualification

```text
python3 tools/build_setup.py -- cargo test --locked -p native-sql-in
python3 tools/build_setup.py -- cargo clippy --locked -p native-sql-in --all-targets -- -D warnings
```

The installed shared source contract includes real process outage/restart, rate and
WAL confirmation checks. It requires trusted local storage; overlay storage is
correctly refused. Do not disable that guard. The direct process probe above does
not need a WAL and remains useful in that environment. The ordinary CLI smoke case
lives in the package's `smoke.toml` and uses review/install/test/apply normally.

## When it fails

A missing declared field, bad timestamp or malformed source document is an explicit
configuration failure. A failed poll reports loss through the existing host path.
An over-budget record is refused rather than dropped or truncated. A missing source
or HTTP/database failure leaves uncommitted positions replayable. Install missing
build tools named by preflight; inspect the fixed failure category without copying
credentials or source data into logs. See the package README for its exact schema,
retention requirements and bounded resource limits.
