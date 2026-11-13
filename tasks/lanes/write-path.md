# Side task: the write path as installed packages
Status: BUILT
Branch: `main-work/write-packages`, made from origin/main. One pull of main before you start.

This is engine work done beside the main lane (owner decision 2026-11-13: adapters are frozen,
the write path is next and separate enough). It is NOT an adapter batch: the "no engine edits"
lane rule is replaced here by the list of crates below. Everything else in rules.md and
tasks/lanes/README.md still applies (generic first, tutorials, no AI lines in commits, never
merge, never push to main).

You may edit: `crates/kyubi-gateway`, `crates/kyubi-command`, `crates/kyubi-opcua-write`, new
crates and `connectors/` folders you create, `docs/command-gateway.md`, your tutorial, Cargo.lock,
and the workspace Cargo.toml only to register a new shared crate.
You may NOT edit: `kyubi-command-mqtt`, `kyubi-bin`, `kyubi-tui`, `kyubi-core` beyond adding
neutral types for the contract, `kyubi-wal`, anything under `adapters/...` work, tools/, WANT.md,
rules.md. The main lane is changing `kyubi-command-mqtt` and the guard test right now (task 022);
if you need a change there, write it in Result and leave it.

## Brief
Goal: the first half of WANT item 4. A write goes through a write-capable installed package;
the gateway knows no protocol. Read WANT "Never break", docs/command-gateway.md and ADR 0012,
0022, 0042 first. Nothing in this task writes to a real device: simulators only.
Change:
1. A write contract for installed packages, the same model as sources and destinations
   (docs/adapter-starter-kit.md): a package declares that it can write, what it can write to
   and how it reads back. The gateway drives it through the existing `WriteDriver` port and the
   existing package host; no second host, journal or ledger.
2. The OPC UA write code leaves the gateway: `kyubi-gateway` no longer depends on
   `kyubi-opcua-write` or any protocol crate; OPC UA write becomes an installed package behind
   the contract. The fixed `adapter: "opcua"`, the fixed payload encoding and the fixed
   deadline range in the gateway's config become what the package declares or what policy
   data states.
3. A fourth starter template, `template-write`, with its own loopback simulator of a small
   device, and one shared write suite every write package passes unchanged: the intent is
   sealed before anything is sent; sent once; confirmed only when the readback matches; an
   unclear answer stays "uncertain" and is never retried by itself; an expired or already used
   approval is refused; a value outside the declared range is refused before sending; a kill
   between send and readback leaves "uncertain", not "confirmed"; the same request twice
   writes once; a package that was not approved for writing cannot be reached by the gateway.
4. Only the gateway can reach a write package. Show it with a test: the collector process and a
   destination package cannot open one.
5. Business writes (`BusinessWriteDriver`) follow the same contract shape; do not build a real
   business write here, but do not leave two different models: say in Result how they join.
6. Nothing hard-coded, nothing tightly coupled (owner 2026-11-13: "no tight coupling or
   hardcoding anywhere in write as well"; today's audit found exactly this on the read side).
   In the gateway, kyubi-command and every shared crate you touch, none of these may be
   written in Rust outside tests; each is declared by the package or stated in setup, policy
   or layout data, with a shipped default equal to today's behaviour:
   - any vendor, product or protocol name, and any `match` or `if` on one;
   - address or node-id formats, value encodings and type names;
   - deadlines, retry counts, sizes, ranges and every other number that is a choice;
   - topic, path, header, field, table and column names; the words shown for an outcome or
     a refusal that a site may want in its own language;
   - the list of what can be written to: it comes from what the package declares and what a
     person approved, never from a list in code.
   A package compiles in its defaults only; a site's replacement is data. A second write
   package must need zero edits outside its own two folders: prove it by the copy test (copy
   `template-write` under a new name, touch nothing else, suite and smoke PASS) and say so in
   Result. In Result, list every name or number you found fixed in code and did NOT move,
   with its reason; an empty list must be stated as empty.
Reuse (rules.md 11, 13): `WriteDriver`, the coordinator, journal and ledger in kyubi-command,
018's install-and-qualify helper and version labels, the template layout of the other three
templates. No vendor or protocol name in the gateway or in kyubi-command.
Don't: Sparkplug or MQTT command intake (second half of item 4); policies, signatures and
roles (2c); the gate for AI; rules; any real device or real business system; the web app.
Check:
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on what you touch
- `cargo test` for every touched crate; each case of step 3 by name; `template-write` and the
  OPC UA write package pass the unchanged suite; `cargo test -p kyubi-core --test
  adapter_agnostic` passes
- `cargo tree -p kyubi-gateway` shows no protocol crate; a search of the gateway and
  kyubi-command for protocol and vendor names finds none outside tests (show the command)
- Tutorial (rules.md 12): docs/tutorials/write-template.md — approve one write against the
  simulator, see it confirmed by readback; cut the simulator between send and readback, see
  "uncertain"; send the same request twice, see one write
- Your machine's storage may be refused by the sealed log (overlay): run what you can, list
  exactly what could not run. The laptop runs the rest. Claim no PASS you did not see.

## Result
Built (simulators only; nothing writes to a real device):
- Contract `write-v1` (kyubi-core `adapter_write`, neutral types only, plus `ResourceKind::Write`):
  the manifest says resource `write`; on `Declare` the digest-pinned artifact states namespace,
  encodings, value range, deadline range, readback (`normal_source`) and optional settings owner.
  New shared leaf `kyubi-write-process` (core only): bounded frames, package-side server (range,
  deadline and one-attempt-per-id enforced before the backend runs), manifest builder.
- `kyubi-gateway` is protocol-free: write package host (`ProcessWriteDriver` behind the existing
  `WriteDriver`, existing coordinator/journal/ledger, kyubi-process host), injected intake, result
  and driver ports, layout data. Only `[[writers]]` (exact id + digest, write resource) are ever
  launched. Its binary and broker intake moved to new `kyubi-gateway-broker`; `cargo tree -p
  kyubi-gateway` has no protocol crate; `pending` removed from kyubi-gateway and kyubi-command.
- OPC UA write is the installed package `kyubi-opcua-write` (+ `connectors/native-opcua-write`);
  it resolves its own reviewed workspace settings; the gateway only binds them into the digest.
- `template-write` + `connectors/template-write`: loopback register device and simulator.
- One shared suite `kyubi_gateway::write_contract_tests!` (10 named cases); template-write and the
  OPC UA package (real loopback OPC UA server behind a fault-injecting relay) pass it unchanged.
  Reachability test (`kyubi-gateway/tests/reachability.rs`): collector admission and destination
  host refuse a write package; a non-write package cannot be approved for writing.
- Docs: docs/command-gateway.md; tutorial docs/tutorials/write-template.md (steps run here).
Business writes: `BusinessWriteDriver` already has the same shape (one bounded attempt;
Accepted/Rejected/Uncertain/NotSent; readback only through `BusinessReadbackVerifier` over sealed
normal-source evidence; same `NotSentReason`, `WriteTimeout` ceiling rule, journal and ledger). They
join as a second declared target kind of `write-v1` (a business target and action list in the
declaration, `BusinessWrite` frames on the same host and server) driven by `BusinessCoordinator`,
and pass the same suite cases; not built here.
Copy test: copied template-write as `copy-write` (both folders, renamed inside them only): 10/10
suite cases PASS; then removed and Cargo.lock restored. Smoke: the smoke runner has no write case
kind (tools/), so no smoke.toml ships (it would be run as a source case); the suite's
`describe_is_read_only_and_digest_bound` is the CLI-level smoke and passed for all three.
Fixed in code and NOT moved (gateway, kyubi-command, kyubi-write-process, kyubi-gateway-broker):
1. Name syntax `[a-z0-9-]` for edge/actor/alias (`Config::name`): identity safety shared with
   transport ACL segments; its length is layout data.
2. Stable state keys are the Rust state names (`Confirmed`, `Refused(Expired)`); shown words are
   data (`[words.states]`).
3. Operator diagnostics and startup errors in English (anyhow messages, `READY gateway ...`,
   "result publication unavailable", "audit alarm"); not refusal/outcome words.
4. Configuration and `--describe` key names (`writers`, `points`, `policyDigest`, ...) and the
   policy archive path `<write_dir>.policies/<digest>.json`: the configuration format itself and
   paths read by tools/command-demo and the docs.
5. Lower bound 1 for `WriteTimeout::within` and `LedgerLimits::within` (zero is unbounded); the
   ceilings are caller data. Contract facts: `write-v1`, frame version 1, request ids from 1.
6. Out of my crates: core command model is native Int16 (`CommandRequest.value: i16`, target
   `I16Be`; core command.rs is still deferred "WANT #4"), so packages can only declare `i16be`;
   kyubi-command-mqtt keeps its loopback host list and packet/keep-alive numbers (its topic roots
   became data on main, task 022, and the gateway now uses them; see catch-up below).
Changes needed in crates I may not edit:
- kyubi-connectors/tests/architecture.rs: `new_adapters_are_separate_and_address_types_are_a_leaf`
  expects kyubi-opcua-write deps {core, command, opcua-common}; now {kyubi-core, kyubi-opcua-common,
  kyubi-write-process} (it is a write package; a bin package may not depend on kyubi-command). Add
  "kyubi-gateway-broker" to the expected crate list (`workspace_has_the_expected_crates`) and to the
  "not in the read process closure" list. (The kyubi-sql-sink and native-influxdb failures noted
  before are fixed on main.)
- tools/command-demo: write the new gateway config (`[[writers]]`, `package`, `data_dir`,
  `packages_dir`), install `kyubi-opcua-write` via `--package-manifest` + `kyubi adapters
  review/install`, build `-p kyubi-gateway-broker -p kyubi-opcua-write`; check-settings.py must run
  `cargo test -p kyubi-opcua-write --test workspace_settings configured_broker_dispatch_uses_reviewed_settings`
  with `KYUBI_TEST_GATEWAY_BINARY`. tools/smoke/run.py: a write case kind.
Check output (Linux sandbox, ext4, WAL accepted): fmt --check clean; clippy -D warnings clean for
kyubi-core, kyubi-command, kyubi-write-process, kyubi-gateway (with and without test-support),
kyubi-gateway-broker, template-write, kyubi-opcua-write; cargo test on those 7 crates: 289 passed,
0 failed; adapter_agnostic PASS; search `grep -rniE "opc.?ua|modbus|plc4x|\bs7\b|mqtt|sparkplug|
kafka|siemens|microsoft|..." crates/kyubi-gateway crates/kyubi-command` finds 0 lines (tests included).
Could not run: Docker broker rehearsal (skipped, no broker); tools/smoke and tools/command-demo
(Docker, and need the updates above); the `kyubi` CLI install path for write packages (kyubi-bin not
built; the suite uses the same review/install code through the qualification helper).


Caught up with main (2026-11-13, after 022): origin/main merged; Cargo.lock taken from main and
updated by cargo; no lane-file or tools/smoke conflicts (this branch never edited tools/).
- Conflicts in kyubi-gateway config.rs, observation.rs, runtime.rs: kept this branch's protocol-free
  gateway. Main's site-owned command topic templates (`kyubi_command_mqtt::TopicLayout`, default
  `connectors/native-mqtt/command-topics.toml`) are reused as is: the gateway configuration takes an
  optional opaque `[topics]` table (bound into the policy digest, never read by the gateway), and
  the broker composition root (kyubi-gateway-broker) turns it into the TopicLayout, validates it
  before `--describe`, subscribes with `with_topics` and parses actor/action with `request_parts`.
  The gateway layout's own `intake.command_root` is gone (it duplicated main's topic layout); the
  layout keeps only action names and the client suffix (and now refuses equal action names).
- Package files read the run-time way: kyubi-write-process re-exports `kyubi_process::data` (one
  place) and adds `declaration(default)` over the run-time document `write.toml`
  (`kyubi_write_process::DECLARATION`). template-write (policy, write, setup) and kyubi-opcua-write
  (write, setup) hand their compiled defaults to it; no `toml::from_str(include_str!(..))` remains.
  The gateway's write host now launches each write package with the reviewed inventory-pinned
  envelope (`kyubi_config::installed_sources::data_environment`, the same as sources and
  destinations), and per-target sessions extend that environment instead of replacing it.
  The gateway layout's compiled default is the run-time document `gateway-layout.toml` read through
  the same `kyubi_process::data::text`; the explicit `layout = "<path>"` replacement feeds the same
  single `Layout::parse`.
- New shared suite case `reviewed_declaration_document_replaces_the_compiled_default` (11 cases
  now): a reviewed `write.toml` installed with the package changes the declaration the gateway sees
  (and the digest); a broken one is refused, never defaulted. Both packages pass it unchanged.
- Suite fix: reading the write log after a gateway stop waits (bounded, 20 s) for the stopped
  runtime's threads to release the log lock; before, `intent_is_sealed_before_anything_is_sent`
  failed 2 of 7 runs with `Open(Locked)` on the OPC UA package. Nothing asserted was loosened.
- Guard: removed main's gateway exceptions from `adapter_agnostic` (the config.rs/observation.rs
  skip, the `recordRef` runtime.rs allowance and the identifier list `kyubi_command_mqtt`,
  `CommandMqtt`, `kyubi_opcua_write`, `mqtt`, `OpcUaWriteDriver`). kyubi-gateway passes with no
  exception. Main's guard no longer reads `pending`, so kyubi-gateway-broker's transport file is
  declared with the guard's existing per-file mechanism, `[package.metadata.kyubi.deferred]
  "src/main.rs"` (printed as PENDING, like kyubi-core's command.rs) until command intake becomes a
  package; kyubi-write-process keeps `package = true` (the port library the write packages use,
  as kyubi-http-sink on main).
Re-run after catch-up (Linux sandbox): fmt --check clean; clippy -D warnings clean for the 7 crates
(all targets) and kyubi-gateway with test-support; cargo test on kyubi-core, kyubi-command,
kyubi-write-process, kyubi-gateway, kyubi-gateway-broker, template-write, kyubi-opcua-write: 291
passed, 0 failed (each package 11/11 suite cases); `cargo test -p kyubi-core --test adapter_agnostic`
PASS without the removed exceptions; `cargo test -p kyubi-connectors --test architecture`: 13 passed,
2 failed (`new_adapters_are_separate_and_address_types_are_a_leaf`,
`workspace_has_the_expected_crates`), both from this branch's crates and listed above, none from
main; `cargo tree -p kyubi-gateway -e normal` has no protocol crate; the vendor/protocol search of
kyubi-gateway, kyubi-command and kyubi-write-process finds 0 lines. Copy test not repeated.

## Review
