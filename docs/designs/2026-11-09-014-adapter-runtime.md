# DESIGN-PASS-2026-11-09-014 — Adapter runtime and web removal

Status: r2 web removal approved and in progress; adapter integration pending. Revision r2, 2026-11-09.
Story: [014](../stories/2026-11-09-014-adapter-runtime.md).
Parent: [013 r2](2026-11-09-013-web-onboarding.md), complete acceptance linked
from the story. Baseline main 02286e0, verified private origin.

## Problem and proposed scope

Package installation and a source-process library exist, but run.rs constructs
native OPC UA directly. The missing capability is installing an implementation
and using it through normal configuration/collection/WAL, not more UI styling.
User explicitly requests removing web. Preserve reusable application actions,
configuration stores, credentials, installed packages, audit and WAL.

## ADR mapping and material decision

| ADR | Constraint | Proposed treatment |
|---|---|---|
| 0001 / 0011 | Core ports; adapters own protocols; Source is read-only | Preserve; SourceFactory resolves implementations instead of owning driver behavior |
| 0037 | Independent package identity, source-v1, pinned package/config, existing revision authority | Reuse installed registry and host; real external collection and replacement implementation proof |
| 0033 | Captured validated limits and immutable revision/CAS authority | Extend existing owned schema only where a consumer needs it; preserve user settings/history |
| 0036 | Web-primary bundled transport | Supersede presentation direction following current explicit user request; record formal amendment before removal |

The corresponding web/configuration parity wording in rules/playbook must record
this explicit scope change after design approval. It is not silently marked N/A
using an old ADR. CLI/file access remains; no replacement graphical interface is
selected. Model/schema acceptance is carried forward, not claimed by this change.

## Ownership and flow

```mermaid
flowchart LR
    FILE[Reviewed connection settings / package pin] --> RESOLVE[Proposed registry-backed composition resolver]
    CLI[Proposed CLI install/test/discover/select] --> APP[Retained shared application actions]
    APP --> FILE
    RESOLVE --> NATIVE[Kyubi-owned Source adapter]
    RESOLVE --> PROCESS[Existing bounded source-v1 host]
    PROCESS --> DRIVER[PLC4X bridge owns driver / protocol behavior]
    NATIVE --> WORKER[Existing source lifecycle workers]
    DRIVER --> WORKER
    WORKER --> WAL[Existing single sealed WAL writer]
```

Arrows represent data/control ownership, not an operator pipeline. Process
supervision stays in Rust; packages never open the WAL. Schema declarations drive
configuration validation; protocol identity is separate from implementation ID.
Diagram source structure checked; rendered preview not inspected.

## Implementation sequence

1. Record ADR0036 presentation withdrawal, update active instructions/docs and
remove web/ and kyubi-web presentation implementation, dedicated web binary and
launcher wiring. Trace imports before deleting: retain actions used elsewhere.
Preserve historical stories/ADRs as history; do not erase evidence or user data.
Verify normal remaining CLI entry points and native build. Commit separately.
2. Expose existing package review/install/list through CLI with exact reviewed
hash/trust consent. Add generic connection declarations to existing revision
bundles, including adapter identity/version/digest, settings, runtime and secret
references, selected resources. No competing store or executable shell string.
3. Wire installed source-v1 sessions through existing source workers and WAL.
Resolve native adapters by registered identity; preserve existing OPC UA config
compatibility. Reuse process admission, cancellation and bounded exchanges.
4. Verify actual install/configure/test/discover/select/review/activate/run/read/
verify/restart from CLI. Prove PLC4X-backed collection and an independent Kyubi-owned adapter
through the same host, with real driver packages/simulators. PLC4X stays outside core.

No protocol implementation-specific UI or new lifecycle engine. A plugin alone
cannot confer audited command capability. Existing business contract remains
separate and compatible; do not force business resources into telemetry frames.

## Safety, settings and failure behavior

Reuse existing package limits and runtime policy; any new tunable must have its
owner/default asset/unit/range/activation/file/CLI path documented before coding.
No live hot-path configuration reads. Invalid/missing runtime or changed pinned
package must refuse activation without replacing the previous active revision.
Treat installed code as explicitly trusted, not sandboxed. Preserve process
cleanup, cancellation, bounded admission and error redaction. Preserve seal-before-
acknowledgement, source origin binding, sole writer and command approvals/readback.
No credential export, auto-trust, data deletion or retry of ambiguous writes.

## Alternatives and acceptance traceability

| Choice | Reason / trade-off |
|---|---|
| Reuse registry/process host/workers | Addresses missing integration; avoids parallel lifecycle and WAL machinery |
| Add more native protocol switches | Rejected: does not deliver installed independent implementations |
| Keep web but hide it | Rejected: user requested deletion |
| Replace with another graphical interface now | Rejected: user will supply UX; runtime repair first |

Story A01 covers removal/build/remaining CLI behavior. A02–A03 cover real installed
workflow and sealed evidence. A04 covers PLC4X and Kyubi-owned adapter coexistence through the same host. A05–A08 cover refusal, recovery, configuration and safety.
Fixtures alone cannot close real driver acceptance. Actual simulator/runtime
availability is unverified; establish prerequisites without assuming access.

## Approval, verification and as-built record

Presented r2 for discussion; web-removal approval is recorded below. rules.md explicitly says
“Development starts only after explicit approval of the presented design/revision/scope.”
Preparation is read-only plus these two documents. Scoped implementation gate and
full parent carry-forward are in the story; no full-workspace/ignored tests.
No implementation/as-built claim. Formal ADR amendment, implementation, scoped
checks and criterion evidence follow only after approval.


## r2 — explicit user scope correction

PLC4X drivers are the primary driver integration, through a Java bridge at the
language-neutral host boundary. Kyubi-owned adapters are peers behind the same
contract. Driver selection/settings and protocol behavior belong in that bridge,
not shared runtime switches. Capabilities must reflect each driver's actual
support. Existing configurations remain compatible; no additional OPC UA
implementation is required in this pass. This explicitly supersedes the earlier
same-protocol proof prerequisite for this pass, following the user's correction:
“we are going to use plc4x drivers. and yes kyubi can have its own adapters as well”.
Record the corresponding contract amendment before implementation. Read-only
ingress does not grant write capability. At preparation time no implementation or r2 approval was claimed; later web-removal approval is recorded below.


## Approval and active removal scope — 2026-11-09

Joe Leovin explicitly approved r2 web removal: “go ahead and implelemnt delete
the web”. Implement A01 first as its own commit; adapter A02–A08 remain pending.
No new frontend, replacement UI or protocol development in this removal commit.
Retain shared application services, existing CLI commands (except web), user data
and all pre-existing edits. Remove only web-specific ontology projection/types;
retain ontology parsing, validation, proposals and existing readers.
Scoped gate: fmt, affected kyubi-bin all-target Clippy, architecture test, focused
CLI regression rejecting removed web command and parsing retained administration
commands, native binary build/help and read-only CLI smoke checks. No full suite.

Removal diagnosis: affected-crate Clippy found the web-only application factory
and read-only lease wrapper now unused. Removed those presentation entry wrappers,
retaining Backend, validation, editing, revision and worker services. No allow-dead-code
exception or shared action removal. Rerun the affected gate after this correction.


## As built — A01 web removal

Implemented step 1 only: frontend/assets and web crate, composition, launchers,
exclusive dependency and web-only projection/lease wrappers removed. Shared
backend actions and saved data retained. ADR0038 records explicit withdrawal;
active rules/guides and parent records identify historical web scope.
A01 native gate/smoke evidence is recorded in the story; A02–A08 pending.
Diagram describes remaining and proposed ownership; rendered preview unverified.
No driver runtime capability is claimed from this removal.
