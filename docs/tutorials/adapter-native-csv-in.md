# Read published CSV files without changing them

This source is like reading a stack of dated sheets: the filename and physical line identify each observation. It only reads the source;
Kyubi owns sealing the observations and reporting poll failures as loss.

## Try it

From the repository root with Python 3.11+, the pinned Rust toolchain and build
prerequisites installed (use `python` instead of `python3` on Windows):

```text
python3 tools/build_setup.py -- cargo build --locked -p native-csv-in
python3 crates/kyubi-source-process/tests/source_probe.py connectors/native-csv-in/smoke.toml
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

For real input, configure an absolute watched folder and optional `timestamp_column`.
Publish UTF-8 header CSV using a temporary non-`.csv` name followed by an atomic
rename. Retain published files unchanged. Each logical row includes
`identity: {file, sha256, line}` (physical record start line) and exact field strings.
Quoted multiline fields and CRLF are supported. A changed full-file digest is a
new version, never mistaken for an already-consumed file. A producer must not delete
inputs based on these provisional adapter positions.

## Installed qualification

```text
python3 tools/build_setup.py -- cargo test --locked -p native-csv-in
python3 tools/build_setup.py -- cargo clippy --locked -p native-csv-in --all-targets -- -D warnings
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
