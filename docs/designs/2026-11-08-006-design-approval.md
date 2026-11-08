# DESIGN-PASS-2026-11-08-006 — User approval before development

Status: User-directed policy transcription; no roadmap implementation approval

Story: [PASS-2026-11-08-006](../stories/2026-11-08-006-design-approval.md).
Author self-review, 2026-11-08, private main 86920d1. No independent approval or
review invented. The user's exact request authorizes recording this instruction;
no general exception for future documentation/design approval is introduced.

## Constraint mapping

| Source | Constraint and treatment |
|---|---|
| Current user instruction | Present each completed technical design for discussion; only explicit approval permits development. Supersedes older automatic Ready-to-development text. |
| [Rules](../../rules.md) | Retain full acceptance, diagram, architecture/safety and scoped delivery gates; add separate design approval gate. |
| [ADR 0001](../adr/0001-hexagonal-architecture.md) | Runtime dependency/ownership boundary unchanged; no new ADR needed for contributor approval workflow. |

## Proposed rule and workflow

Record one canonical gate in rules and link/align existing entry points. Read-only
investigation and story/design preparation may proceed. Present a concise discussion
summary with design link/revision, diagram, outcome/scope, alternatives/trade-offs,
ADR fit, configuration/safety/UX impact, acceptance and verification. Mark Awaiting
approval. Only an explicit user/design-owner approval of that presented revision
permits implementation. Store approver/date/message/revision/scope in story/design.
Silence, elapsed time, Ready, previous blanket access or a generic roadmap continue
must not be reinterpreted as approval of a newly prepared design.

```mermaid
flowchart LR
    PREP["Read-only investigation and story/design preparation"] --> DISCUSS["Present design revision and diagram for discussion"]
    DISCUSS --> WAIT["Awaiting explicit approval"]
    WAIT -->|"User approves identified design scope"| APPROVE["Record approval evidence"]
    APPROVE --> DEV["Implement and verify approved design"]
    DEV -->|"Material design / scope / ADR / safety / acceptance change"| DISCUSS
    DEV -->|"Checks pass within approved scope"| SHIP["Commit and private push under existing delivery authorization"]
```

Approval is per design, not per shell command or minor implementation step. Continue
already approved work without repetitive approval. Starting a different unapproved
design or materially changing the approved design requires discussion/approval.
Approval of design does not waive access boundaries, command authorization, safety,
testing or acceptance. No approval is backdated into historical work.

## Changes, alternatives and verification

Update rules, AGENTS, playbook, checklist, story/design guides and templates plus
root contributor entry. Reuse their existing authority/navigation; no new tracker,
service, dependency, CI or automated enforcement. Remove conflicting Ready/no-new-
approval language; retain efficient execution after the explicit design gate.
Rejected: automatic approval from silence/blanket continuation (violates request),
approval after every substep (unnecessary), rewriting old pass history (false record).

| AC | Planned evidence |
|---|---|
| AC01 | Presentation checklist and Awaiting approval state. |
| AC02 | Explicit revision-bound approval record fields and no inferred approval. |
| AC03 | Material-change approval and within-design continuity. |
| AC04 | Active instruction consistency scan; historical records unchanged. |
| AC05 | File/anchor links, UTF-8/whitespace, diagram structure, scope and no code diff. |

No runtime/API/WAL/schema/tunable/UI/secret/resource changes. Local document checks
only; no Cargo/Docker/platform or actual graphical-render qualification.

## As-built

Recorded the exact user-requested approval policy in nine active documents plus
this story/design pair. Reconciled contradictory Ready/automatic-proceed language,
added approval evidence fields and updated discussion/approval diagrams. No new
runtime architecture or ADR decision; no roadmap implementation approved or started.
Local document gate passed: 114 file/anchor links, 10 diagram structures, UTF-8/
whitespace and active-guidance assertions. Detailed AC/gates in linked story.
No material deviation; actual user design approval is not fabricated. This policy
transcription does not supply permission to implement a future design.
