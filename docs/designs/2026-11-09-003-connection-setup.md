# DESIGN-003 — Connection setup, r1

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; implementation and qualification in progress.
Story: [003](../stories/2026-11-09-003-connection-setup.md).
Inherits [parent architecture, ADR matrix, theme/security/state contracts](2026-11-09-002-web-operator-workspace.md)
and [0036 proposed amendment](../adr/0036-web-primary-operator-interface.md).

## Current path and proposed ownership

Reuse [WorkspaceIo setup actions](../../crates/kyubi-core/src/ports.rs),
[typed setup models](../../crates/kyubi-core/src/connection_setup.rs) and
[registered declarations](../../crates/kyubi-bin/src/adapter_settings.rs).
Existing OPC UA preparation is evidence, not proof of generic business setup.
Expose bounded application jobs behind the management transport, retaining exact
draft/review generations. Do not call terminal render/controller functions.

Adapter identity and capabilities supply fields, identity requirements and trust
semantics; UI renders common forms. Secrets are references, never serialized back
as values. Shared review binds exact material/settings and expected revision.
Public fingerprint comparison remains independent; endpoint discovery is offered
only if the adapter supports it. A host discovery probe does not auto-select a
less secure endpoint. No permission follows from a successful test.

```mermaid
sequenceDiagram
    participant UI as Configure setup
    participant APP as Rust setup service
    participant AD as Installed adapter
    UI->>APP: Begin draft with adapter identity
    APP-->>UI: Declared requirements and safe references
    UI->>APP: Test exact draft generation
    APP->>AD: Bounded read-only probe
    AD-->>APP: Capabilities or structured trust/failure result
    APP-->>UI: Result bound to draft; no activation
    UI->>APP: Separate explicit material review when needed
```

## ADR fit, contracts, risks and alternatives

0001/0033: reuse ports/revision authority; no UI-owned policy. 0027 continuity
survives web migration via proposed 0036. 0030 keeps business resources typed.
The parent links the actual ADRs. Reuse existing certificate infrastructure and
adapter profiles; do not generalize protocol-specific trust decisions away.
Reject adapter-specific screens, arbitrary HTTP execution and automatic trust.
Cancellation stops interest/admission; in-flight trust/local effects need explicit
outcome, not a false rollback claim. No active workspace overwrite on failure.

Required before implementation-ready: concrete versioned job/result DTOs,
installed-package discovery/lifecycle boundary and management authentication.
Resource/timing tunables retain typed owners and non-default file/UI consumer
proof. No new settings values chosen in this design. Render public paths/identities
with wrap/copy/details, not raw JSON or dense diagnostics by default.

## Acceptance and qualification

SET01 → capability form/installation; SET02 → trust review/probe; SET03 → drafts
and generation invalidation; SET04 → handoff/real activation/readback; SET05 →
structured failure and preserved active revision. Use story's narrow gate.
No transport/code/data changes yet. Diagrams reviewed structurally, not rendered.
Backend gaps and proposed flows remain unqualified; user design approval pending.

## As-built review checkpoint

This workspace now has an executable first review projection in the common web
shell. The [parent as-built design](2026-11-09-002-web-operator-workspace.md#as-built-first-executable-review-slice)
records actual ownership, security, policy, native ports and limitations. The
child-specific proposed diagram and acceptance still describe the complete
required outcome; a rendered page is not completion of those remaining flows.

## Resumed r1 wiring: existing settings port — 2026-11-09

This implements already-approved shared setup/settings actions, not a new renderer
architecture. User confirms web-only new operator UI and requests the port.
ADR 0001 keeps behavior behind ports; 0033 retains repository/file review/CAS;
0031 retains explicit trust; 0036 makes web primary with frozen new TUI work.

Actual migration inventory: web has add/test/review plus interface preferences;
WorkspaceIo already has edit_connection_settings, component_settings,
edit_component_settings and edit_source_settings, but web exposes none. Native
business registration, schema import and complete command forms are still absent
and cannot be created by relabelling these settings operations.

```mermaid
flowchart LR
    C["Configure: selected connection / exact signal"] --> E["Existing connection/source editor port"]
    O["Configure: operational settings"] --> D["Existing declared component owners"]
    D --> E
    E --> F["Web declared setup form: captured values, immutable IDs, context"]
    F --> CXT["Web editor target-generation guard"]
    CXT --> T["Existing test / review / exact confirm ports"]
    T --> A["Unchanged settings authority and activation notice"]
    R["Web runtime-policy editor"] --> JOB["Session-local job identity and current result"]
    JOB --> P["Existing start_settings / poll_settings CAS"]
    P --> A
```

Rust returns adapter/draft/context/immutable IDs. Web holds unsaved input only.
New setup explicitly resets old edit context before testing. Opening existing
settings binds existing target/revision in the port; the UI does not infer targets
from labels or arbitrary JSON. Generic component owners use the same form and
confirmation, with no vendor-name switches. Defaulted fields are advanced by
schema metadata, not a hardcoded per-protocol field list. Close/back retains
recoverable form values where applicable; starting another target is explicit.
No new lifecycle, secret store, tunable or core port. Existing read-only admission
applies to setup operations. Save returns owner activation guidance; no false live
activation. Alternatives rejected: separate per-vendor screens, duplicated
validation, TUI parity, LLM-generated controls. Story PORT01–PORT05 map to these
entry points and tests. Diagram structure checked; rendered preview not inspected.

Runtime settings inclusion recorded before implementation: WorkspaceIo.start_settings /
poll_settings is the existing central policy editor, distinct from component owners.
Port that read/CAS-save path too. Preserve u64 values as decimal strings in the web
DTO and parse in Rust; do not round through JavaScript numbers. Explicit one-field
before/after review binds the loaded repository revision. Backend requires explicit
confirmation and existing repository CAS; invalid/stale input preserves the active
snapshot. Add PORT06: actual non-default runtime value through web, stale refusal,
file/CLI readback and reopen. No new store or policy validator.

## As-built settings slice

The web transport exposes existing connection/source/component editors and
start_settings/poll_settings runtime policy. It introduces no new core port,
settings store, protocol client, validation authority or supervision engine.
All setup-prefixed operations retain the existing edit-ownership gate. Rust
returns declared fields, captured values, immutable IDs and structured context;
web runs existing test/review/confirm. Runtime fields are decimal strings, and an
explicit reviewed SettingsEdit is passed to existing repository CAS. Desired
revision and actual runtime activation remain distinct.

Configure now has selected Connection settings, Operational settings with declared
owners and Runtime settings, plus per-signal Read settings. Interface settings stays
separate. Back from a dirty settings form requires Keep editing or explicit discard.
Close while a save/poll is pending is disabled. Returning from existing editing resets
backend edit context before a fresh connection task; hiding/reopening setup clears
old test/review output while retaining the new-connection field draft.

Defaulted optional fields are advanced by schema metadata, not vendor-name branches.
PKI help was corrected in its owning base declaration and byte-checked compatibility
export; no data/settings values changed. Existing inactive declaration-bound exports
may need a refreshed metadata review after that help digest change. Source/core
protocol and WAL formats are unchanged. Real/native and simulated/component evidence
are distinguished in the story; no full child, adapter-host or compliance closure.

Before final runtime port delivery: add session-local runtime job identity and one
bounded current-result slot over the existing consumptive poll_settings port.
Concurrent tabs may resume/read the same in-flight job; duplicate polls return its
same result, while stale job IDs refuse with reload guidance. A second mutation
cannot replace an in-flight save. No durable authority, retry engine, settings
store or tunable is added. This supplies the job/result correlation required by
approved r1, preserving existing repository CAS and uncertain-save visibility.

Before delivery, bind setup requests to the editor target generation as well as
the existing draft/digest. Another tab opening a different source must invalidate
the previous editor before any test/review/confirmation can affect the new target.
Closing a superseded editor does not reset the newer target. This supplies the
approved exact-target/stale contract without a new core port or authority.
