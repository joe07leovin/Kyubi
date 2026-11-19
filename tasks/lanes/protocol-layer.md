# The shared protocol layer, and the Sparkplug split on it
Status: BUILT, partly: 1-3 and 6-8 built; 4 mostly; 5 built through the package pipe and the
collection worker, not yet reachable from the running collector (see Result) (owner decided
2026-11-19: "one proto through which all traverse ... it can be implemented, no further debate")

Branch: main-work/protocol-layer, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/clr-core.md and tasks/lanes/protocol-layer.md on branch main-work/protocol-layer, then build it.`

## Decision (owner, 2026-11-19)
In .NET terms: protocol codecs are the language compilers; this layer is the runtime's I/O
libraries every program uses; the CLR core (profiles compiled into tables) is IL plus JIT; the
Kyubi model and ontology are the common type system. Three tiers:
1. ONE shared protocol layer, crate `kyubi-protocol`, library only, protocol-agnostic, used by
   every adapter and package through its ports: connection and reconnect with backoff, TLS and
   certificate options, credential references resolved through the existing provider, bounded
   buffers, and re-exports of the existing hold-until-sealed handoff and CLR ports where that
   keeps one import path. Its own dependencies: core infrastructure only (kyubi-core, kyubi-fs,
   kyubi-security, kyubi-process). No protocol knowledge.
2. Protocol codecs, one small library-only crate per family (first: `kyubi-sparkplug`, the
   Sparkplug B protobuf codec, topics and templates now in kyubi-mqtt), depending only on core
   infrastructure and kyubi-protocol. Never one crate holding every protocol.
3. Adapters and packages: `kyubi-mqtt` (the MQTT output) and `native-mqtt-in` (the source,
   started on branch wip/sparkplug-split) both use kyubi-protocol and kyubi-sparkplug, and
   nothing of each other.

## Build
1. Architecture rule first (crates/kyubi-connectors/tests/architecture.rs): name the two tiers
   explicitly (PROTOCOL usable by every adapter and installed package; codec crates library
   only, depending only on infrastructure and PROTOCOL, each used only by the packages and
   adapters of its family, declared as data in the crate's [package.metadata.kyubi] family =
   "..."). No other rule is widened; the existing adapter and package rules keep working.
2. Create kyubi-protocol by moving, not copying, the generic parts out of kyubi-mqtt (TLS
   options, credentials, reconnect/backoff, bounded buffers); kyubi-mqtt then uses them.
3. Create kyubi-sparkplug by moving the codec (sparkplug_proto, Sparkplug encode/decode,
   topics, templates) out of kyubi-mqtt; kyubi-mqtt uses it; its pinned golden payloads stay
   byte-identical.
4. Finish the Sparkplug split from wip/sparkplug-split: native-mqtt-in as its own package crate
   on kyubi-protocol, kyubi-sparkplug, kyubi-clr, kyubi-push-source, kyubi-source-process; the
   rest of adapters/sparkplug-in Review 1 (no hard-coded values, Rust guidelines audit, peer
   review F11: replay's uncovered wait and detached task on exit).
5. Live settings, never a restart (owner 2026-11-19: "live tuning is a must, we can't depend on
   restarts"). An approved settings revision is validated by the host (a bad one is refused,
   the old stays, the reason is shown) and sent to the running package as a "settings N"
   message on the existing host pipe. Each setup.toml field declares `apply = "live"` (next
   decision uses it: buffer size, reconnect waits, deadlines, batch and speed limits, topics and
   language with the CLR's atomic table swap) or `apply = "reconnect"` (host, port, TLS, login:
   drain, reconnect on the same process, resume; nothing lost: held until sealed, QoS 1
   redelivery). A smaller buffer stops intake until under the limit, never drops. The sealed
   log records "connection X on revision N at time". Undo is applying the previous revision.
   Proof: one shared host conformance test every installed package runs: each live and
   reconnect field changed while running, value in effect, same process id, nothing lost or
   doubled. native-mqtt-in and kyubi-mqtt must pass; Result lists every other package pass or
   fail with the reason, and each failure goes into tasks/known-holes.md by name.
6. Two-way, protocol-agnostic (owner 2026-11-19: "write driver and read driver should be
   agnostic, not MQTT specific"). Reading stays on the generic families (push:
   kyubi-push-source Codec; poll: kyubi-plant-source Driver); native-mqtt-in is wiring only:
   the generic push host + the Sparkplug codec / CLR profiles + kyubi-protocol's connection.
   Writing uses the existing generic gateway (kyubi-command WriteDriver port: policy,
   approvals, audit, never twice, read-back through the normal reader stay in the gateway);
   add one Sparkplug WriteDriver (NCMD/DCMD through kyubi-sparkplug, connection through
   kyubi-protocol), one attempt, Accepted / Rejected / Uncertain / NotSent. Simulator only; the
   real plant's policy allows no writes. Fix the leak in the generic push port: `parse(body,
   query)` takes a neutral message address (topic, path), the HTTP reader adjusted in the
   same change; no protocol word left in generic code.
7. Gateway decoupled (reviewer's coupling audit 2026-11-19, peer review F08): kyubi-gateway
   today builds the OPC UA write driver itself (kyubi-opcua-write, kyubi-opcua-common), uses
   kyubi-command-mqtt's topic layout and has the text "opcua" in config.rs and observation.rs.
   The gateway takes write drivers only through the WriteDriver port, as installed packages
   (reviewed and installed like adapters); the OPC UA driver becomes such a package, the
   Sparkplug driver is the second. Command intake transport is injected the same way. After
   this, kyubi-gateway depends on no protocol crate and names no protocol.
8. One architecture rule added with the two tiers: generic crates (core basics, source and
   destination hosts, push and poll families, gateway, command, the base program) depend on no
   protocol, codec or adapter crate; no adapter or package depends on another adapter or
   package (shared code moves into a library crate both use).
9. Not in this lane: moving other adapters' own TLS, credential and reconnect copies onto
   kyubi-protocol (they follow one at a time, like the CLR readers lane); list each one found.
Rules checked first in review: architecture rules not widened beyond the two named tiers, no
hard-coding, no tight coupling, reuse (moves, never copies), Rust guidelines audit.
Check: fmt; clippy -D warnings; the architecture tests; kyubi-mqtt (goldens byte-identical),
kyubi-sparkplug, kyubi-protocol, native-mqtt-in tests; `cargo test --workspace --no-fail-fast`
(name refused tests). The reviewer runs the live plant test and the smoke cases on the laptop.

## Result
BUILT, partly. Steps 1, 2, 3, 6 and most of 4 are built; step 5 (live settings) is NOT built.
Merged wip/sparkplug-split first (clean merge; its CLR, handoff and native-mqtt-in work is in).
- 1 Architecture: `PROTOCOL` (kyubi-protocol) is a named tier usable by every adapter and
  installed package; codec crates are found from data (`[package.metadata.kyubi] family`, not a
  package), library only, on infrastructure + PROTOCOL, used only by packages/adapters of the
  same family (new tests `protocol_layer_is_a_library_on_core_infrastructure_only`,
  `codecs_are_libraries_on_infrastructure_and_protocol_used_only_by_their_family`). No other
  rule widened; the Review 1 failure (kyubi-mqtt crossing its ports) is gone: 18/18 pass.
- 2 kyubi-protocol (moved, not copied, from kyubi-mqtt): TlsOptions (rustls, explicit
  provider, bounded PEM files), Credentials (+ user prefix for virtual hosts); reconnect waits
  are the existing kyubi_core::retry::Backoff, re-exported (no second backoff), now used by
  kyubi-mqtt's transport, native-mqtt-in (doubling, new policy `retry_max_ms`) and the write
  driver. Not moved: "bounded buffers": the source bound is the handoff's `Bounds`, taken per
  call (a smaller one stops intake, never drops); kyubi-mqtt's only other queue is the NCMD
  inbound one of the publisher. Hold-until-sealed and CLR are NOT re-exported: that would make
  PROTOCOL depend on kyubi-push-source/kyubi-clr, outside its allowed infrastructure.
- 3 kyubi-sparkplug (moved): wire model (Payload, Metric, DataType, MessageType with all 8
  types, ids, BdSeq), protobuf (`proto`), topic namespace (`topic::{Topic::parse, format}`),
  template values, command encoding. kyubi-mqtt re-exports them (old paths keep working);
  context-driven templates (kokonoe_template) stay in kyubi-mqtt: they read the context model,
  which a codec may not. Goldens byte-identical (context_goldens 3, kokonoe_sparkplug 23 pass).
- 4 native-mqtt-in on kyubi-protocol + kyubi-sparkplug, nothing of kyubi-mqtt (its own topic,
  namespace, datatype-name and bdSeq copies replaced by the codec's). Review 1 F11: replay has a
  deadline per publish and for the last PUBACK, all waits from policy (`replay_ack_wait_ms`,
  `close_ms`, keep-alive, inflight, `simulator_queue`), and its acknowledgement task is aborted
  on every exit. Not done: a full Rust-guidelines audit of the 4,000 merged lines; kyubi-mqtt's
  read-back test still uses native-mqtt-in as a dev-dependency (tests only).
- 5 Live settings, partly. BUILT: (a) every setup field may declare `apply = "live"` or
  `apply = "reconnect"` (absent = only a new process takes it); `SetupAdapter::apply_change`
  says what a change needs and names a field that cannot change while running. (b) "settings N"
  on the existing source pipe: `SourceOperation::Settings { revision, settings }` answered
  `SettingsApplied { revision, reconnected }` or `SettingsRefused { revision, reason }` (a
  refusal never ends the session). (c) Host validation first (`Session::apply_settings`): a
  value outside its declaration, a changed field without live apply, or a changed login
  reference is refused with its reason, nothing is sent, the old revision stays. (d) The
  collection worker takes revisions between reads (`ProcessSource::with_revisions`) and its
  first record under one is a sealed `SourceTransition::Revised` ("connection X on revision N
  at time", the revision in `selected`, not a new epoch; read-back epochs ignore it). (e) The
  MQTT reader declares all 16 fields (3 live: language with a fresh reader, retained, empty
  report; 13 reconnect) and applies them on the same process: live into the next decision;
  reconnect = unsubscribe (what the broker already sent is still admitted), wait until every
  admitted reading is sealed and acknowledged, then reconnect with the new revision (the
  loopback broker now answers UNSUBSCRIBE). Undo is applying the previous revision.
  Proof, the one shared check (`conformance::exercise_live_settings`, any installed source):
  native-mqtt-in PASSES `live_settings_take_effect_on_the_running_package` (installed package,
  two brokers, every declared field changed except TLS, which is named as not exercised:
  value in effect, the same process id, 3 refusals keep the old revision, undo, 400 numbered
  readings neither lost nor doubled; then on the collection worker: a refused revision records
  nothing, an applied one records exactly one Revised before any reading under it, nothing
  lost or doubled). NOT BUILT: the port that carries an approved revision from the collector's
  reload into the running worker (reload still replaces the worker), destination pipes
  ("settings N" for sinks; kyubi-mqtt FAILS), the gateway's packages. Every other package FAILS
  the check: no field declares live or reconnect; each is named in tasks/known-holes.md.
- 6 Push port: `PreparedCodec::parse(body, &Address)` / `Codec::parse(.., &Address, ..)`; Address
  = path + decoded name/value parameters; the HTTP listener builds it, line protocol and JSON
  sources read `address.parameters` (their tests pass unchanged). New package
  kyubi-sparkplug-write: WriteDriver, one NCMD/DCMD per command through kyubi-sparkplug, the
  connection through kyubi-protocol; Accepted on PUBACK, Uncertain when no PUBACK came after the
  PUBLISH left (session dropped, never resent), NotSent for a foreign target or adapter, a
  value its datatype cannot hold exactly, no connection or a reconnect wait, a deadline before
  sending. Rejected: never over MQTT 3.1.1 (PUBACK carries no refusal). Not wired into the
  gateway's composition yet (its driver choice is OPC UA only today); native-mqtt-in still owns
  its subscribe loop rather than sitting on a generic push host (there is none for brokers yet).
- 7 Gateway decoupled. Write drivers and command intake are installed packages (reviewed and
  installed like adapters: `ResourceKind::Write` / `Intake`, contracts `write-v1` / `intake-v1`,
  a manifest `command` declaration with the written channels' adapter id, frame bound and open
  wait as data). New generic crate kyubi-write-process: host side `PackageDriver` (a
  `WriteDriver` over the package process) and `PackageIntake`; package side `serve_driver` and
  `serve_intake`. The gateway pins both packages (`[driver]`, `[intake]`: id, version, digest),
  resolves them with the installed-package resolver (`resolve_native`, sharing its lookup with
  `resolve_instance`) and names no protocol: the target adapter id and read-back origin come
  from the driver's manifest; topics, broker and session bounds are the intake's own settings;
  the workspace's driver policy is found by the driver's manifest id and interpreted by the
  driver package, which returns canonical settings the policy digest binds. Packages: the OPC
  UA driver (kyubi-opcua-write, its workspace-settings logic moved out of the gateway), the
  Sparkplug driver (kyubi-sparkplug-write: settings document `[sparkplug_write]` validated by
  its setup declaration, metric per address), the MQTT intake (kyubi-command-mqtt; its
  hard-coded session values moved to its policy file). kyubi-gateway depends on kyubi-core,
  -command, -config, -fs, -process, -security, -wal and kyubi-write-process only; the
  adapter-agnostic guard's gateway exceptions are removed and it passes.
  Failure cases (tests): far side hangs: the gateway's deadline ends the attempt, the process is
  killed, Uncertain, the next command gets a fresh process (pipe test); rubbish or a crash after
  sending: Uncertain, then recovers; a frame cut short: NotSent; a package that will not start,
  refuses (reason shown on one line), or does not answer: the target does not open; 200 attempts
  in a row each answered once; hostile text in an address or metric name stays data; a foreign
  target is refused before the package; intake under a queue of one loses nothing and keeps
  order (49 of 49), a foreign topic is reported, results go out; down broker: Down events, the
  package reconnects itself (installed intake test); driver against a closed port: NotSent
  (installed OPC UA and Sparkplug tests); settings outside the profile refused at open.
- 8 Architecture rules added: `generic_crates_depend_on_no_protocol_codec_or_package` (core
  basics, source and destination hosts, push and poll families, gateway, command, the pipe,
  the base program: no kyubi-protocol, codec, family or package dependency) and
  `no_adapter_or_package_depends_on_another_adapter_or_package` (no crate depends on an
  executable adapter or package). The storage/UI/file-format crates in the old ADAPTERS list
  (wal, tui, parquet, mapping) are not protocol adapters and stay as they were. 20/20 pass.
- Shared code reused, not copied: the bounded frame reader now lives once in kyubi-process
  (the destination host and the source package server both use it; the gateway pipe too).
- 9 Own TLS/credential/reconnect copies still outside kyubi-protocol: kyubi-iec104 (tls.rs),
  kyubi-front-door (encryption.rs), kyubi-connectors OPC UA (session/transport reconnect),
  kyubi-kafka, kyubi-ingest-json (traversal retry), native-http-json and sealed-link (logins),
  reqwest/tiberius/mysql_async TLS in the database and webhook destinations.
Load and security (tests): write driver: tests/simulator.rs in kyubi-sparkplug-write, all 5
(far side down: NotSent + no retry inside the wait; silent far side: Uncertain, one connection
only; hostile text in a metric name stays payload data; foreign or `#` addresses refused).
Read path unchanged and proven by native-mqtt-in subscribe (21) and installed_source (1).
Checks (this container, Linux, CARGO_PROFILE_DEV_DEBUG=0, KYUBI_SKIP_DOCKER_TESTS=1):
`python tools/affected.py` (base origin/main, 64 crates): fmt ok, clippy -D warnings ok,
architecture ok (20/20), tests: every crate passes except 5 kyubi-bin tests, all environmental:
```
error: 3 targets failed:
    `-p kyubi-bin --bin kyubi`
    `-p kyubi-bin --test parquet_export`
    `-p kyubi-bin --test workspace_cli`
== tests: FAILED
AFFECTED RUN FAILED: base origin/main, 64 crates, head d5d2946
```
- settings::tests::loading_refuses_a_readiness_deadline..., workspace_cli (2): "cannot tell who
  is importing" (the container has no USER); with USER set all PASS.
- run_kokonoe::tests::collector_delivery_follows_synced_appends...: its fault store reports
  "ntfs", trusted only on Windows (kyubi-wal fs_kind); unchanged by this lane, Windows-only.
- parquet_export: needs KYUBI_PARQUET_DUCKDB_PYTHON (duckdb); not installed here.
The reviewer's laptop run (Windows) is the deciding one. New proofs: kyubi-write-process pipe
(all cases), kyubi-gateway 5 + fixture install, kyubi-opcua-write, kyubi-sparkplug-write 6,
kyubi-command-mqtt installed intake, native-mqtt-in 22 + 2 (incl. live settings), adapter-agnostic.
Tutorial: docs/tutorials/031-write-driver-packages.md (install the Sparkplug driver and the
intake, the gateway describes its policy, three refusals); every step run here with the stated
output. Live settings have nothing to try yet: the collector does not send revisions.
