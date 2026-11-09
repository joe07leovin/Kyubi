# PLC4X source-v1 bridge

Read-only Java bridge over Apache PLC4X drivers. This is adapter implementation
work under [design 014 r3](../../docs/designs/2026-11-09-014-adapter-runtime.md).
Reviewed installed-source connections now collect through `kyubi run` and the
existing sealed WAL. Installed-source changes require a collector restart.

```mermaid
flowchart LR
    HOST[Kyubi bounded source-v1 host] --> BRIDGE[Java bridge]
    BRIDGE --> DRIVER[PLC4X classpath driver selection]
    DRIVER --> SOURCE[Source or disposable simulator]
    SOURCE --> DRIVER --> BRIDGE --> HOST
```

The bridge owns a single driver connection. Kyubi owns supervision, scheduling,
reconnect, admission and WAL. Supported operations are describe/open/read/close;
browse, subscriptions, history and writes are not advertised. Declare addresses.
Scalar encodings preserve exact integer widths and floating-point bits; arrays
and unsupported types fail visibly. One bad address refuses its batch rather
than silently omitting it. Receive time is assigned by the host; no PLC timestamp
is invented. stdout contains source-v1 frames; failures use fixed categories.

Build with Java 21 and Maven (`mvn test package`). The pinned Maven/Java image
and qualification evidence are recorded in story 014; no end-user Node service
or Docker requirement is introduced. Dependencies are pinned in pom.xml; included
driver services and Apache notices are merged into the executable jar.

Runtime invocation requires explicit `--request-bytes`, `--reply-bytes` and
`--json-depth` capacities after `java -jar <artifact>`. There are no hidden bridge
defaults for these budgets. The reviewed runtime profile must supply them from
host-owned settings. `request_timeout_ms` belongs to the package declaration;
its unit, bounds and owned default are in adapter.template.toml. Driver URL
options belong to PLC4X, not shared Rust. Do not put credentials in URLs.

`package.py --jar <jar> --describe <captured-describe-reply> --out <new-directory>`
creates an exact-hash local package. It does not execute code. The Rust package
review validates it, and the host rechecks the running implementation's identity,
capabilities and protocol inventory. Qualification never means every PLC4X driver or hardware
works. Diagram source checked; rendered preview unverified.


The explicit network rehearsal is `python connectors/java-plc4x/tests/rehearsal.py
--image <already-pulled-digest-pinned-image>`, from the repository with the jar
built and native package CLI available. It installs only into a new disposable
workspace, starts an isolated read-only Modbus fixture (no published ports), then
runs `plc4x_wire` with explicit fixture variables. It checks register 42, closes
and starts a fresh process, feeds the Source port and checks drained shutdown.
Owned containers/network are removed in finally. Default tests without those
variables are explicitly NOT QUALIFIED as a real PLC4X rehearsal.
The library Source wrapper is also exercised with a Python child for drain,
correlation failure, cancellation, downtime evidence and reconnect.

## Configure a reviewed installed source

Use the existing workspace (`--config <channels.toml>` when not selected globally).
First review/install the package with `kyubi adapters`; installation does not run
code. Then:

```text
kyubi connections template sources.toml --adapter kyubi-plc4x-java --version 0.1.0 --id my-plc --program <absolute-java-executable>
kyubi connections review sources.toml
kyubi connections test sources.toml --trust-runtime
kyubi connections apply sources.toml --confirm <review-digest> --trust-runtime
kyubi run
```

Edit the generated candidate before reviewing. It contains the **complete desired
installed-source catalogue**, an expected revision, exact package pins, runtime
executable fingerprint, declared settings, selected channels and required budgets.
Existing native connections and mappings stay in the same workspace. Export with
`kyubi connections export <new-file>` to change an existing connection. File writes
refuse overwrites. Changed/stale candidates require another review; failed tests
retain the stored revision. Review/test do not collect or activate.

For this bridge, set runtime `arguments` to:

```toml
arguments = ["-jar", "{artifact}", "--request-bytes", "{request_bytes}", "--reply-bytes", "{response_bytes}", "--json-depth", "{json_depth}"]
```

These are standalone argv tokens expanded without a shell; the host never infers
Java from a package name. Fill the adapter's endpoint/timeout settings and declare
its canonical addresses and lossless encodings in `connections.channels`, e.g.:

```toml
channels = [{ protocol = { namespace = "modbus-tcp", code = 4 }, address = "4x00001:UINT", encoding = "u16be" }]
```

This example is fixture-specific, not a universal Modbus address prescription.
`connections discover <candidate> --id <source> --trust-runtime` only works when
the package advertises browsing. This bridge explicitly requires declared addresses.
It does not discover the network or grant writes. This source-v1 bridge does not
declare credential authentication. Opt-in source-v2 packages can use
[host-resolved environment references](../../docs/credential-references.md).
Certificate/preparation actions remain unsupported for installed packages; never
substitute inline secrets or disable validation to bypass those requirements.

```mermaid
flowchart LR
    FILE[Operator candidate TOML] --> REVIEW[Shared validation and exact review]
    REVIEW --> TEST[Bounded read-only readiness test]
    TEST --> BUNDLE[Existing audited revision bundle / CAS]
    BUNDLE -->|collector restart| RUN[kyubi run / existing Source supervisor]
    RUN --> HOST[Bounded process host]
    HOST --> BRIDGE[Reviewed Java runtime and PLC4X package]
    RUN --> WAL[Existing sole sealed WAL writer]
```

The stored desired revision is not a live activation claim. `kyubi run` rechecks
pins and seals source lifecycle/activation evidence. Independent `kyubi read` and
`kyubi verify` inspect the resulting WAL. Restart retains channel identity and
records downtime. Native connection hot handover remains supported; changes to
installed connections/runtime profiles retain the running snapshot until restart.

Source-policy defaults are candidate seeds in
[`config/source-process-defaults.toml`](../../config/source-process-defaults.toml),
never live fallbacks. Every field must be present in the stored candidate:

| Fields | Meaning / units | Validation / activation |
|---|---|---|
| `interval_ms` | Delay after each completed read, ms | Positive, bounded by global input-poll admission; restart |
| `reconnect_ms`, `request_timeout_ms`, `close_timeout_ms` | Retry delay, exchange and child-exit deadlines, ms | Positive, global timer admission; restart |
| `request_bytes`, `response_bytes`, `io_buffer_bytes`, `payload_bytes`, `cursor_bytes` | Frame, pipe buffer, value and continuation budgets, bytes | Positive, global capacity admission; buffer/payload no larger than response; restart |
| `channels`, `values`, `json_depth` | Selection/page items, samples per read, child JSON nesting levels | Positive, global capacity admission; restart |

Core validates the captured policy; Rust owns pacing/reconnect/framing/admission.
Only the candidate generator reads the seed asset. Adapter-owned settings follow
their package schema. Runtime paths/argv are operator-owned, absolute and hash-bound;
the executable pin does not attest every library in an externally managed JRE.
Local trusted code runs with the Kyubi account's permissions; this is not a sandbox.


Polled drivers capture current state, not a complete history of intervening
changes. Disconnect gaps are explicit; changes between successful polls may be
unobservable. Sealing received observations does not turn polling into lossless
source history. Java is required only for this adapter, not every Kyubi deployment.
