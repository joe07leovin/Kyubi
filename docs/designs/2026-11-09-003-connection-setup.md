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
