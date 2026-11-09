# ADR 0037 — Installed adapters and explicit context models for onboarding

Status: Accepted for implementation by Joe Leovin, 2026-11-09: “ok proceed” in
response to the explicit r2 + ADR0037 approval question. Implementation in progress;
acceptance is not claimed. Date: 2026-11-09.
Story: [013 FULL01–FULL09](../stories/2026-11-09-013-web-onboarding.md).
Technical design: [013 r2](../designs/2026-11-09-013-web-onboarding.md#r2--functional-onboarding-and-an-aligned-adapter-browser).

Current amendment: [ADR 0038](0038-web-removal-and-driver-priority.md) removes
the web presentation and changes the active driver priority to PLC4X plus
Kyubi-owned adapters. Preserve the neutral registry/source/runtime boundaries;
browser-only acceptance below is historical. Adapter runtime acceptance remains
unfinished and moves through the shared actions and CLI under story 014.

## Problem and relationship to existing decisions

Onboarding cannot be completed by rendering a declaration while Source construction
is tied to native OPC UA, or by importing arbitrary cells while semantic validation
and publication require Isa95Path. The user requires an installed/available adapter
browser, real install/connect behavior and explicitly selected company models.

Extend [0001](0001-hexagonal-architecture.md)/[0011](0011-sources-and-sinks.md),
[0020](0020-connection-workspace.md), [0029](0029-business-connector-platform.md),
[0033](0033-local-runtime-policy.md) and [0036](0036-web-primary-operator-interface.md)
only as below. Propose additive identity vocabulary under
[0002](0002-canonical-hash-encoding.md); retain its old bytes/codes.
Retain [0022](0022-command-adapter-boundaries.md) write isolation,
[0023](0023-runtime-mapping-activation.md)/[0024](0024-source-handover.md) sealed
handover, [0031](0031-shared-certificate-preparation.md) trust profiles,
[0032](0032-native-business-outbox.md) recovery and
[0034](0034-audit-reader-and-sdk-boundaries.md) dependency boundaries.

## Proposed decision

1. Introduce a neutral application-owned installed-adapter registry shared by
   setup and collector construction. Native and external implementations register
   independent identities/versions with declared resource/operation capabilities.
   No UI/vendor switch or host source edit to install a compatible package.
2. Installed packages are explicitly trusted local code. Validate exact versioned
   manifest, hashes, source/provenance, prerequisite/platform/contract and bounded
   contents before atomic registration; pin version/digest in configuration. No
   install scripts, arbitrary shell strings, automatic device access or write grant.
   Configured catalogs/local import populate Available with actual packaged artifacts.
3. Preserve business plugin v1. Define separate read-only source-v1 process lifecycle
   with correlated bounded describe/open/browse/read/close frames, Rust-owned
   scheduling/admission/supervision and Source events. A Java PLC4X bridge is a
   real implementation behind this contract, not a new core protocol dependency.
4. Preserve existing OPC UA/Modbus/MQTT channel identity codes and canonical addresses.
   For protocols outside those fixed codes, reserve additive `External = 4`, with
   canonical address text `v1:<length>:<protocol-id><address>`. Length is the canonical
   unsigned decimal UTF-8 byte length of protocol-id, without leading zeroes;
   protocol-id is a nonempty lowercase ASCII namespace using letters/digits/dot/hyphen;
   address is the remaining exact nonempty adapter-canonical address. The length
   boundary, not delimiter splitting inside an address, separates the two. Keep
   the existing bounded ChannelAddress envelope. Reject ambiguous/noncanonical forms.
   Do not include adapter implementation ID
   in ChannelId. Old encodings/hashes remain byte-identical. Readers lacking the new
   code fail explicitly; independent known-answer vectors must prove the extension.
   New external origin binding includes package/config identity so unqualified
   replacement observations cannot satisfy a legacy gateway's readback binding.
   Native origins remain unchanged; no implicit write permission follows.
5. Add pure versioned ContextModel/ContextBinding contracts with stable entity/field
   IDs, typed constraints, units and relationships. First interoperable import is
   the strict documented JSON Schema subset in r2; unsupported semantics are refused.
   Supplied ISA profiles are explicit choices. Fresh onboarding selects a model or
   explicitly chooses original/raw-only data; legacy workspaces retain labelled
   historical interpretation without fabricating operator approval.
6. Extend existing immutable revision bundles with optional model snapshots/catalog,
   bindings and generic connection entries. Reuse exact-byte review/CAS/marker/audit
   recovery, with a versioned domain-separated digest that preserves old interpretation.
   No competing model/config database, rewritten old revision or silent fallback.
   Dynamic company mapping and actual egress context must use that model; do not
   force custom fields into ISA site/area/unit merely to fit existing code.
7. Add an injected local CollectorControl action for actual start/status/managed stop
   through existing run/WAL locks/supervision, preserving collection after browser
   closure. Detect ownership; never launch a second writer or equate a stale status
   file with process control. Service installation remains outside this decision.

```mermaid
flowchart LR
    WEB["Web onboarding"] --> APP["Neutral application: registry / model review / collector control"]
    FILE["File / CLI clients"] --> APP
    APP --> NATIVE["Registered native implementation"]
    APP --> HOST["Bounded source-v1 / preserved business-v1 hosts"]
    HOST --> PLUGIN["Explicitly installed package: driver/vendor behavior"]
    APP --> BUNDLE["Existing immutable bundle / CAS / audit"]
    NATIVE --> SOURCE["Existing Source or business-ingress ports"]
    PLUGIN --> SOURCE
    SOURCE --> WAL["Existing single raw writer"]
    BUNDLE --> CONTEXT["Typed model binding / Kokonoe projection"]
    WAL --> CONTEXT
```

Arrows show control/data ownership; this adds no service or operator pipeline canvas.
Core remains free of runtimes, protocol libraries and storage. Any new application
crate/dependency allowance must be explicit in architecture checks, not a relaxed
adapter-to-adapter allowlist. Process plumbing is shared only with real second
consumer proof; business semantics and source sessions remain distinct.

## Consequences, alternatives and acceptance

This is a material feature spanning packages, generic collection, model validation
and UI. It cannot be delivered by a layout-only patch. Keep the same full story
acceptance across supporting commits; no complete claim until install→connect→model
→data→review→actual collection/WAL/reopen and custom-model publication pass through
the native browser. Include same-protocol independent implementation, materially
different protocol/business consumer and real external-process evidence.

Reject a generic workflow engine/marketplace service, silently executing remote
libraries, UI-owned schemas, hardcoded vendor cards and rewriting WAL history.
Preserve old configurations/data/callers, separate command approval, independent
readback and ambiguity. A package/model grants no gateway authority. No regulatory,
hardware, cross-platform or arbitrary-language qualification follows from this ADR.

No implementation approved or performed yet. Structure/links checked; rendered
Mermaid unverified. Detailed settings, compatibility and focused gates are in r2.
