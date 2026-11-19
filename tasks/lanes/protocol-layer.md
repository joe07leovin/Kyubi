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
5. Not in this lane: moving other adapters' own TLS, credential and reconnect copies onto
   kyubi-protocol (they follow one at a time, like the CLR readers lane); list each one found.
Rules checked first in review: architecture rules not widened beyond the two named tiers, no
hard-coding, no tight coupling, reuse (moves, never copies), Rust guidelines audit.
Check: fmt; clippy -D warnings; the architecture tests; kyubi-mqtt (goldens byte-identical),
kyubi-sparkplug, kyubi-protocol, native-mqtt-in tests; `cargo test --workspace --no-fail-fast`
(name refused tests). The reviewer runs the live plant test and the smoke cases on the laptop.

## Result
