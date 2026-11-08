# DESIGN-PASS-YYYY-MM-DD-NNN — Technical outcome

Status: Draft

- Story: [PASS-ID](../stories/YYYY-MM-DD-NNN-title.md)
- Parent feature design / roadmap / complete acceptance links:
- Author/review record, date, baseline branch/HEAD:
- Scope and non-goals; existing user work/data to preserve:

## Discussion and approval record

- Presented design revision/path, discussion date/message and summary:
- Status: Ready for discussion / Awaiting approval / Approved:
- Explicit approver/date and exact approval message/reference:
- Approved revision and scope; unresolved decisions:
- Material changes and renewed approval evidence:

Present the completed design/diagram, alternatives, ADR fit, risks, scope and
acceptance to the user. Development begins only after explicit approval; Ready,
blanket access, silence or generic continuation does not establish approval.
Follow the [approval gate](../../rules.md#technical-design-discussion-and-approval-gate).

## Problem and current behavior

Describe the actual CLI/TUI/runtime path, current implementation and reproduced
evidence. Link relevant files/symbols so a new contributor can find them. Separate
implemented facts, assumptions and proposed work. State the desired outcome.

## ADR conformance and open decisions

Read the ADRs and amendments; fill the matrix with actual constraints and impact.

| ADR link / status | Applicable decision or constraint | Proposed application and conformance/change needed | Evidence / decision owner or unresolved question |
|---|---|---|---|
| [applicable ADR] | [specific constraint] | [how the design meets it or proposed amendment] | [source/contract/check or genuine pending decision] |

- New/superseding ADR needed? Link proposal and relationship, or explain why not.
- Missing/stale/conflicting ADR or current-user requirement and its treatment:
- Decisions genuinely blocking dependent implementation (otherwise none):

An unresolved material conflict is not permission to code a workaround. Do not
silently weaken the user requirement, reinterpret accepted ADRs or invent approval.

## Proposed design, ownership and reuse

- Domain/application ports and invariants; shared infrastructure implementations:
- Adapter-specific behavior, composition wiring and presentation responsibilities:
- Existing mechanisms/files/symbols reused, alternatives to duplication:
- Dependencies and protocol/vendor/language/UI/OS/storage/cloud variation:
- Actual materially different consumers supporting shared-capability claims:

## Contracts and data/control flow

Describe relevant inputs/outputs, schema/version/identity, validation, error states,
ownership and lifecycle. Include a mandatory subject-specific explanatory diagram
before marking Ready; follow the [diagram contract](../../rules.md#technical-documentation-diagram-contract).
Name actual components/concepts, relationships, ownership, current/planned scope and
relevant trust/storage boundaries. Replace the example below; a placeholder does
not satisfy acceptance. Explain
admission/backpressure, cancellation, concurrency, stale/duplicate requests,
activation/restart, retry and recovery where affected. No new hot-path store lookup.
Mark unaffected contracts N/A with a reason; the diagram itself cannot be N/A.
Do not invent a framework/port in prose.

```mermaid
flowchart LR
    INPUT["Replace: actual input / caller"] --> OWNER["Replace: actual owning component"]
    OWNER --> OUTPUT["Replace: actual output / consumer"]
```

Explain these actual nodes, arrows, evidence/source links and qualification limits.
Record diagram structure checks and whether rendering was actually inspected.

## Configuration, compatibility, safety and UX

| Affected setting or stored format | Owner / authority / default asset / unit / bounds | File/TUI access, activation, migration and evidence |
|---|---|---|
| [setting/format, or N/A reason] | [single authority and captured consumer] | [observable behavior and preserved old data] |

- WAL/audit/receipts, independent readback, approvals, expiry and uncertain outcomes:
- Secrets/trust/encryption/access and disposable write/failure fixture boundaries:
- Memory/queue/disk growth, timeout bounds and deployment/platform assumptions:
- TUI structured states, keyboard/focus, honest activation and shared application action:
- Rollout/rollback/recovery and qualification limits:

## Alternatives and trade-offs

| Alternative | Accepted/rejected and concrete reason | Consequence/risk |
|---|---|---|
| [existing mechanism or smallest alternative] | [evidence-based decision] | [cost, coupling, compatibility, resource or operator effect] |

## Implementation sequence and acceptance traceability

List the smallest necessary implementation steps in dependency order. Do not
expand into unrelated refactors. Preserve the story's complete parent acceptance.

| Story AC | Designed component/contract and source location | Observable verification / required evidence |
|---|---|---|
| AC01 | [actual responsibility] | [normal workflow/consumer/readback plus relevant failure check] |

## Verification and qualification

Link the story's scoped test gate. Explain relevant consumer/platform expansion,
format/data compatibility checks and any unqualified hardware/soak/security claim.
Documentation-only changes use document/link/coverage/whitespace checks with reasons
for excluding runtime gates. Follow pinned toolchain/logging/resource rules.

## As-built review

- Actual implementation and source/commit references; deviations and reasons:
- Final ADR conformance and any new/amended ADR status:
- Story evidence links / criterion coverage; unresolved risks/qualification:
- Design status and review record (actual reviewers only; no invented approval):

Complete this review before claiming closure. The containing commit plus verified
private delivery can identify the final artifact; no self-referential commit needed.
