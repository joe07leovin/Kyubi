# DESIGN-PASS-2026-11-08-003 — Canonical cross-tool contributor instructions

Status: As-built verified; see linked story for delivery evidence

Story: [PASS-2026-11-08-003](../stories/2026-11-08-003-agent-playbook.md).
Baseline: private main 6ea4def, 2026-11-08. Review: author self-check against the
current request, rules/workflows and ADR 0001; no external review invented.

## Problem and current behavior

The repository has rules, a checklist and story/design contracts, but contributors
using different AI tools need a discoverable navigation and resume protocol.
Instructions must not depend on chat memory or a particular model remembering
previous conversations. No repository file can guarantee every client loads it.

## ADR conformance

| Reference / status | Applicable constraint | Design application | Evidence / decision |
|---|---|---|---|
| [ADR 0001 — Accepted, with amendments](../adr/0001-hexagonal-architecture.md) | Keep domain ports neutral, infrastructure/adapter behavior owned correctly and composition limited to wiring. | Link architecture and require ownership/variation review; no runtime changes or dependency additions. | Playbook workflow and existing design template. |
| [rules.md](../../rules.md) and story/design workflows | Complete acceptance, separate design, scoped gates, preservation and accurate delivery claims. | Canonical playbook navigates these sources rather than superseding or copying them into each tool. | Entry links, Ready steps, handoff and closure sections. |
| Current user requirement | All AI-assisted contributors follow one playbook across tools. | Repository-level requirement plus portable bootstrap and thin entry pointers. | No automatic-compliance/autoload claim; contributor verifies instructions were actually read. |

No new ADR is needed: contributor guidance adds no runtime architecture decision.
No accepted ADR or source acceptance contract is weakened. Platform/tool security
instructions still apply; repo prose cannot override them or authorize disclosure.

## Proposed design and ownership

- AI_PLAYBOOK.md is the tool-neutral navigation, execution and handoff protocol.
- rules.md remains engineering-policy authority; stories, designs and ADRs retain
  their separate purposes. Links point to actual current documents, not chat copies.
- Root README, AGENTS and rules make the playbook discoverable. CLAUDE.md,
  GEMINI.md and .github/copilot-instructions.md are minimal Markdown pointers to
  it, not independent policy copies or a certified client compatibility matrix.
- A portable prompt lets contributors explicitly load the playbook in any client
  that does not discover repository instructions. Verify loading manually; no
  vendor-specific installer, setting format, hook or service is introduced.
- Handoffs update the existing story/design with exact branch/HEAD, owned edits,
  criteria/evidence, live jobs and next action. Readers verify against current Git
  state before resuming. Work is neither complete nor running just because prose
  says so. Overlapping contributors respect file ownership and current authority.

## Alternatives and trade-offs

| Alternative | Decision / consequence |
|---|---|
| Duplicate the full rules in each client file | Rejected: independent copies drift. Thin links preserve one authority. |
| Assume AGENTS.md is loaded by every tool | Rejected: no such cross-client behavior was verified; explicit bootstrap is required when needed. |
| Introduce a policy plugin, CI gate or agent scheduler | Rejected: outside scope and not needed for the requested contributor playbook. |
| Put the playbook only in chat | Rejected: new contributors/models lack reliable chat memory. Repository artifacts are inspectable. |

## Acceptance traceability and implementation sequence

| Story AC | Designed artifact | Verification |
|---|---|---|
| AC01 | Canonical root file and linked entry pointers. | File/link checks. |
| AC02 | Startup checklist and portable bootstrap. | Read-order/Ready requirements. |
| AC03 | Policy navigation and constrained execution. | Cross-check with rules/checklist/ADRs. |
| AC04 | Resume/handoff contract. | Required state/evidence/job/next-step fields. |
| AC05 | Explicit limits and manual loading guidance. | No unsupported enforcement/client claims. |
| AC06 | Collaboration/private-data/authorization boundaries. | Scope and disclosure review. |
| AC07 | Local validation and private scoped delivery. | Document gate and final Git scope. |

Sequence: write this story/design first; create playbook and thin pointers; add
existing entry links; validate; record as-built/evidence; commit/private push.

## Safety, compatibility and qualification

No runtime/API/configuration/WAL/operator UI/storage changes. No credentials or
private code are sent to a provider or external service by these files. Actual
contributors remain responsible for their tool's data controls and user scope.
The folder map includes confidential strategy only as a relevant private reference,
not an instruction to upload it. Historical stories/designs remain unchanged.

Verification is documentation-only. No client autoload behavior, automated
enforcement, runtime, platform/hardware or agent orchestration is qualified.

## As-built review

Implemented the nine planned documentation files: canonical playbook, three thin
tool pointers, three existing entry links and this story/design pair. No design
deviations or ADR changes. ADR 0001 boundaries remain untouched. Local links,
UTF-8, whitespace and all seven AC mappings checked; detailed gate/evidence is in
the linked story. No runtime, client-autoload or automated-enforcement qualification
is claimed.
