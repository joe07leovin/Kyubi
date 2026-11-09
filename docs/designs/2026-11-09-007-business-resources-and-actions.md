# DESIGN-007 — Business resources and governed actions, r1

Status: Awaiting approval. Story: [007](../stories/2026-11-09-007-business-resources-and-actions.md).
Inherits [002 architecture, security, theme and ADR matrix](2026-11-09-002-web-operator-workspace.md).
Parent references full CMMS roadmap; no approval or implementation evidence.

## Existing evidence and proposed reuse

[Business catalogue](../../crates/kyubi-tui/src/business_catalog.rs) presents reads.
[ADR 0030](../adr/0030-business-workspace-and-actions.md) records the typed request,
review, coordinator, ownership and independent-readback foundations, as well as
unfinished authenticated vendor dispatch/intake. Reuse those application contracts
and verified evidence resolver; do not reproduce command policy in React or HTTP.
Gateway remains a separate opt-in execution boundary. 0036 amends presentation only.

```mermaid
sequenceDiagram
    participant UI as Business workspace
    participant APP as Rust action application service
    participant AUDIT as Existing command ledger
    participant AD as Vendor action adapter
    participant READ as Independent normal read path
    UI->>APP: Request exact action/resource/revision/parameters
    APP->>AUDIT: Seal request and separate reviewed approval
    APP->>APP: Recheck policy, expiry, ownership and capability
    APP->>AUDIT: Durable execution intent before dispatch
    APP->>AD: One permitted attempt
    AD-->>APP: Outcome including uncertainty
    APP->>AUDIT: Seal outcome; retain claim if needed
    READ->>APP: Fresh original observation and matching evidence
    APP->>AUDIT: Confirmation only on independent match
    APP-->>UI: Linked request / outcome / confirmation
```

## Resources, actions and interactions

Source registry supplies resource kinds, schema/revision, capabilities, polling and
action metadata. List by source/kind with status/freshness; details are business
labels/tables/relations, not generic JSON. Resource identities include connector
instance and dataset; company fields cannot collide with another source schema.
Typed field constraints, read-only/deleted/signature requirements and revision
drift gate forms. Missing atomic preconditions or idempotency are disclosed; disable
unattended mutation where qualification requires it. No fake universal write action.

Action view shows intent/target/baseline/changes/reason/expiry and independent
approver stage. It must not combine requesting and self-approval for convenience.
Render lifecycle timeline linked to Inspect. Distinguish not sent, rejected,
accepted, uncertain and confirmed. Cancellation after dispatch preserves uncertain
state; no retry button until application reconciliation permits a new attempt.
Correlation never claims physical actuation or causality without evidence.

BUS01/02 → resource schema/list/forms; BUS03 → reviewed evidence references;
BUS04/05 → existing command service transport, vendor qualification and independent
readback. Bound list/query/poll/outbox and form bytes through existing owner settings.
Sensitive resource access is backend-authorized; labels do not confer permissions.
Navigation links preserve source context and never create equipment links implicitly.

Alternatives rejected: PLC scalar command form for work orders, API playground,
openMAINT-specific business UI, or callback-as-confirmation. Before implementation:
approve actual vendor transition/preconditions, least-privilege service profile,
transport/intake DTOs and readback matcher; implement missing native composition
inside approved scoped work. Full BUS acceptance remains open until those flows pass.
Use story's focused gate. Diagram structurally checked; rendered/runtime Pending.
