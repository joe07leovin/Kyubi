# PASS-2026-11-09-007 — Business: resources and governed actions

Status: Awaiting approval; r1, no implementation approval.
Parent: [002](2026-11-09-002-web-operator-workspace.md), full WEB01–WEB12 and CMMS
acceptance retained. Design: [007 r1](../designs/2026-11-09-007-business-resources-and-actions.md).
Verified baseline/protected work recorded in parent. No business writes in this pass.

As an operator I use Business (F4) to understand resources by connection/source,
status and asset relationship, and request supported actions safely. Current
catalogue/coordinator code does not prove native vendor dispatch or usable input.
openMAINT is one adapter, not the shared business model or sole supported layout.
Carry forward [business schema workflow](../business-schema-workflow.md) and
[relationship/document acceptance](../business-relationships-and-documents.md).

| ID | Given / when / then | Required evidence; result |
|---|---|---|
| BUS01 | CMMS/CRM/ERP resources arrive → group by connection and declared resource kind, show source status, freshness and useful business details. | Materially different resource schemas; no vendor-name UI switch; Pending. |
| BUS02 | Custom fields/required/read-only/signed fields change → typed details/forms show provenance and drift; unsafe actions unavailable until reviewed. | Company field schema and drift/regression cases; Pending. |
| BUS03 | Reviewed asset/signal/doc links exist → navigate their original evidence; no inferred relationship from similar names. | Business↔reading↔Model/Ontology links; Pending. |
| BUS04 | Supported action requested → exact parameters/revision/reason, separate approver and expiry precede durable dispatch; acceptance stays distinct from confirmation. | Disposable vendor request, deny and independent readback; Pending. |
| BUS05 | Duplicate, concurrent, timeout-after-send or restart → no blind resend, retained resource ownership and visible uncertainty until reconciliation. | Real WAL + disposable adapter failure/concurrency/readback; Pending. |

```mermaid
flowchart LR
    READ["Normal business reads / sealed evidence"] --> VIEW["Business: source, resources, typed details"]
    VIEW --> REQUEST["Explicit action request and separate approval"]
    REQUEST --> GATE["Rust policy / intent / gateway / adapter"]
    GATE --> OUTCOME["Accepted or uncertain outcome"]
    READ -->|"independent later observation"| CONFIRM["Confirmed only after action-specific match"]
    OUTCOME --> CONFIRM
```

Rust owns native HTTP/session/durable delivery/supervision and command mechanics;
adapter owns vendor fields/transitions/matcher. Optional external plugins use the
same versioned boundary. UI has no arbitrary URL/method write editor. Keep credentials
out of forms/results. Settings use declared owner/file/UI actions and snapshots.

Scoped gate: typed resource/permission/drift plus one qualified disposable action
through normal browser and independent read adapter, with duplicate/stale/uncertain
cases. No production writes, broad suites or standalone Python host substitution.
All BUS evidence Pending. Visual shell alone cannot close native business setup
or command transport. Structure checked; actual diagram rendering uninspected.
