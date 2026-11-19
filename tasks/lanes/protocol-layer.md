# The shared protocol layer, and the Sparkplug split on it
Status: BUILT, partly: steps 5, 7 and 8 not built, see Result (owner decided 2026-11-19: "one proto through which all traverse ... it can be
implemented, no further debate")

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
- 5 NOT built. It needs a new operation in the core source/sink wire contract, host validation
  and the sealed "connection X on revision N" record in kyubi-bin, `apply` on every field of
  every setup.toml, and one host conformance test across every package. This container had
  about 4 GB of disk, so neither the workspace nor kyubi-bin could be built to prove it.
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
- 7, 8 (added to the brief while this was built) NOT built: the gateway still builds the OPC UA
  driver itself; no rule yet keeps generic crates off protocol crates or packages off each other.
- 9 Own TLS/credential/reconnect copies still outside kyubi-protocol: kyubi-iec104 (tls.rs),
  kyubi-front-door (encryption.rs), kyubi-connectors OPC UA (session/transport reconnect),
  kyubi-kafka, kyubi-ingest-json (traversal retry), native-http-json and sealed-link (logins),
  reqwest/tiberius/mysql_async TLS in the database and webhook destinations.
Load and security (tests): write driver: tests/simulator.rs in kyubi-sparkplug-write, all 5
(far side down: NotSent + no retry inside the wait; silent far side: Uncertain, one connection
only; hostile text in a metric name stays payload data; foreign or `#` addresses refused).
Read path unchanged and proven by native-mqtt-in subscribe (21) and installed_source (1).
Checks (this container, Linux, CARGO_PROFILE_DEV_DEBUG=0): fmt PASS; clippy -D warnings PASS on
kyubi-protocol, kyubi-sparkplug, kyubi-sparkplug-write, kyubi-mqtt, native-mqtt-in,
kyubi-push-source, native-http-in, native-telegraf-in; architecture 18/18 PASS; tests of those
crates PASS (kyubi-mqtt 82+all integration files, native-mqtt-in 22, write driver 5, http-in
13, telegraf-in 6). NOT run: `python tools/affected.py` and `cargo test --workspace` (the
lock-file change makes every crate affected; no disk for it here). Rules.md 16 proof is owed.
Tutorial: nothing to try yet: the reader and output behave as before, and Sparkplug writes are
not reachable until the gateway can choose the driver.
