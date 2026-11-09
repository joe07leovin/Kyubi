# PLC4X source-v1 bridge

Read-only Java bridge over Apache PLC4X drivers. This is adapter implementation
work under [design 014 r3](../../docs/designs/2026-11-09-014-adapter-runtime.md).
It does not make installed packages collect through `kyubi run` yet.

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
capabilities and protocol inventory. Runtime-profile and collector integration
are still unfinished. Qualification never means every PLC4X driver or hardware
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
correlation failure, cancellation and reconnect. Collector configuration/runtime
profile wiring through normal `kyubi run` is still unfinished.


Polled drivers capture current state, not a complete history of intervening
changes. Disconnect gaps are explicit; changes between successful polls may be
unobservable. Sealing received observations does not turn polling into lossless
source history. Java is required only for this adapter, not every Kyubi deployment.
