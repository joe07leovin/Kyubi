# Poll selected JSON values over HTTP

This source is like checking a noticeboard: each GET captures one current snapshot. It only reads the source;
Kyubi owns sealing the observations and reporting poll failures as loss.

## Try it

From the repository root with Python 3.11+, the pinned Rust toolchain and build
prerequisites installed (use `python` instead of `python3` on Windows):

```text
python3 tools/build_setup.py -- cargo build --locked -p native-rest-in
python3 crates/kyubi-source-process/tests/source_probe.py connectors/native-rest-in/smoke.toml
```

The probe starts an owned loopback simulator, supplies only synthetic credentials,
opens the actual native process contract, and checks original source timestamps.
It terminates the processes and removes only its own disposable state.
Expect:

```text
PASS: GET-only JSON source returned a declared value and source time
```

One GET supplies the selected snapshot, drained over bounded replies before the
next GET. JSON types are retained; formatting may be normalized. The configured
integer Unix-milliseconds source time remains attached across pages. Without a
time pointer, source time is unavailable. This reads current values rather than
recovering every change between polls. An application release is not announced.

For real input, configure an HTTPS base directory ending in `/`, a relative resource
path, a JSON array of unique pointers and an optional time pointer. Bearer secrets
are only `env:NAME` references. Remote plaintext, URL credentials, traversal and
redirects are refused. Root, array and escaped JSON pointers use RFC 6901 semantics.

## Installed qualification

```text
python3 tools/build_setup.py -- cargo test --locked -p native-rest-in
python3 tools/build_setup.py -- cargo clippy --locked -p native-rest-in --all-targets -- -D warnings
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
