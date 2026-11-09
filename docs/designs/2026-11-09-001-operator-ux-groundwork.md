# DESIGN-PASS-2026-11-09-001 — Operator journey, r1

Status: Ready for discussion; no production implementation approval.

Story: [PASS-2026-11-09-001](../stories/2026-11-09-001-operator-ux-groundwork.md).
Preview source: [isolated operator journey](prototypes/kyubi-operator-journey.html).
Parents: [roadmap](../delivery-roadmap.md), [configuration audit](../configuration-audit.md),
[integration roadmap](../integration-roadmap.md). Baseline main 018eac7, 2026-11-09.

## Problem and proposed boundary

The user's F1/F2 screenshots show dense signal metadata, dim labels, unclear
schema authority and stale evidence presented beside historical Up information.
Passing render/backend tests did not establish understandable operator UX.
Prepare one isolated clickable design with real observed names/counts and explicit
simulated outcomes. Do not replace the TUI or add a web API in this pass.

## Existing foundations and actual gaps

| Area | Evidence today | Remaining operator outcome |
|---|---|---|
| Connection setup | [WorkspaceIo](../../crates/kyubi-core/src/ports.rs), [setup host](../../crates/kyubi-bin/src/workspace_ui.rs); secured simulator walkthrough in [PASS-008](../stories/2026-11-08-008-connection-setup-ux.md). | Explain reciprocal trust and errors; endpoint discovery and complete generic business setup are not proven. |
| Installed adapters | [registered setup declarations](../../crates/kyubi-bin/src/adapter_settings.rs) currently register OPC UA. | A neutral port is not an installed language-neutral adapter lifecycle; second independent ingress installation remains open. |
| Selection/context | [workspace](../../crates/kyubi-bin/src/workspace.rs), [mapping UI](../../crates/kyubi-tui/src/workspace_render.rs). | Explicit operator-approved schema, useful defaults with provenance, inline missing-field feedback, multi-edit ergonomics and bounded catalogue navigation. |
| Operations/evidence | [StatusRead](../../crates/kyubi-core/src/operations.rs), [EvidenceRead](../../crates/kyubi-core/src/inspect.rs); PASS-009 readback/storage evidence. | Historical samples cannot establish current liveness. Prior charts and tables need better hierarchy and explicit unknown states. |
| Business/two-way | [ADR 0030](../adr/0030-business-workspace-and-actions.md) defines typed action/readback boundaries. | Native operator inputs, vendor execution and disposable-order confirmation remain unfinished; no ready-business claim. |
| Settings | [ADR 0033](../adr/0033-local-runtime-policy.md), [ADR 0035](../adr/0035-tui-appearance-and-storage-observations.md). | Existing policy/file authority is useful; full configuration contract and accepted operator UX remain open. |

Links name source evidence, not a fresh security, leak, platform or whole-code audit.

## ADR fit and alternatives

| Decision | Application / unresolved issue |
|---|---|
| [0001 ports/adapters](../adr/0001-hexagonal-architecture.md) | Presentation does not own vendor logic, storage, approval or retry. No new shared capability claimed. |
| [0027 terminal shell](../adr/0027-unified-terminal.md) | Still the implemented product. A browser preview is not a superseding decision. Production migration would need an explicit amendment/design. |
| [0030 business actions](../adr/0030-business-workspace-and-actions.md) | Capability-specific resources and independent readback remain mandatory; no scalar PLC form for business updates. |
| [0033 policy](../adr/0033-local-runtime-policy.md) / [0035 appearance](../adr/0035-tui-appearance-and-storage-observations.md) | Preserve authority/revisions and truthful sampled evidence; redesign cannot create competing policy stores. |

Alternatives: another terminal repaint repeats the unvalidated interaction problem;
a full web rewrite commits architecture too early; a pipeline canvas shifts work
onto operators and conflicts with the user's requirement. An isolated task-based
preview is the smallest reversible way to discuss the experience.

## Journey and ownership diagram

```mermaid
flowchart TD
    USER["Operator: design preview only"] --> CONNECT["Connection: capability and trust explanation"]
    CONNECT --> SELECT["Choose data: bounded representative catalogue"]
    SELECT --> CONTEXT["Review meaning: explicit schema and required fields"]
    CONTEXT --> REVIEW["Review changes: draft versus activation"]
    REVIEW --> EVIDENCE["Evidence: age, uncertainty and next action"]
    EXIST["Existing Rust ports: WorkspaceIo / StatusRead / EvidenceRead"] -. "future approved implementation only" .-> USER
    HOST["Existing host and adapters: policy, WAL, trust, execution"] --> EXIST
```

Solid journey arrows are local preview navigation; dashed connection is proposed
reuse, not a running API. No preview-to-device path exists. Diagram structure is
reviewed against this isolation; Mermaid rendering is not claimed inspected.

## State and presentation contract

- Connection name/endpoint are fixtures. Simulated test can show trust waiting,
  refusal or sample success. Trust waiting explains both administrators' roles;
  no button grants a real certificate trust decision.
- Show a small, clearly labelled sample from the observed 5,444 workspace rows.
  Search affects that sample only; select all has an explicit clear counterpart.
- Schema has no preselected standard. ISA-95 illustrates required area/unit;
  company schema choice is explicitly proposed and cannot claim import exists.
  Context is operator-entered, never a predicted equipment relationship.
- Review names exactly what is simulated. Save draft does not activate; local
  activation preview follows explicit confirmation. Back preserves edits.
- Evidence begins from the screenshot's stale sample, not an invented live chart.
  No measured rate is drawn without measurements. Inspectable details are folded.
- Neutral readable labels/values, restrained semantic accents, useful spacing and
  title hierarchy. No raw JSON, alarm-colored low-confidence column or permanent
  empty inspector. Native controls remain keyboard accessible.

No production tunables, credentials, formats, queues, retries or stores change.
Preview data is bounded and memory-only; refresh resets it. No network APIs.
Packaging, remote access/authentication, CSRF, tenancy, mobile/accessibility and
production browser deployment are separate decisions, not hidden commitments.

## Acceptance traceability and review

AC01 uses the source-linked inventory above. AC02–AC06 use the isolated interactive
preview. AC07 uses the ADR matrix and ownership diagram. Check only preview syntax,
main transitions/validation and local documentation links/whitespace. Do not run
Cargo/Docker for these artifacts. Record actual checks in the story.

Discussion: r1 is presented alongside the clickable preview in this chat. User
approval of groundwork permitted this design preparation; acceptance of the
screens and any production implementation remains pending. The next decision is
whether this journey is understandable, before selecting production UI technology.

As-prepared review: local preview interaction checks and responsive overflow checks
passed in installed Edge; no network calls. Story records exact scope and limits.
Production source and running Kyubi remain unchanged. No architectural migration
or completed user acceptance is inferred from a successful prototype check.
