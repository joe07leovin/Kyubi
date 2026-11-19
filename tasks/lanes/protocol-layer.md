# The shared protocol layer, and the Sparkplug split on it
Status: BRIEF (owner decided 2026-11-19: "one proto through which all traverse ... it can be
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
