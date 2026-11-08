# PASS-2026-11-08-003 — Tool-neutral AI contributor playbook

Status: Verified; delivery is the containing commit after confirmed private push

## Story and parent acceptance

As a contributor using any AI model or tool, I need one repository playbook linked
to all governing instructions, stories, designs, ADRs and roadmaps, so tool changes
and handoffs do not lose the project's scope, architecture or acceptance contract.

Request: mandatory instruction playbook for all AI-assisted contributors.
Design: [DESIGN-PASS-2026-11-08-003](../designs/2026-11-08-003-agent-playbook.md).
Parents: [rules](../../rules.md), [story workflow](README.md),
[technical design workflow](../designs/README.md).

## Baseline and scope

Verified before editing: main 6ea4def780e8da89dcd9013f366d5982bf311584,
private origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve
settings.rs residue and tools/local-demo.ps1. Read rules, AGENTS, checklist,
story/design guidance and applicable ADR 0001 before implementation.

In scope: root AI_PLAYBOOK.md, thin CLAUDE/GEMINI/Copilot entry pointers, links
from AGENTS/rules/root README, this story and its separate technical design.
Out of scope: runtime/CI changes, actual client integration/autoload qualification,
tool installation, provider-specific settings, automation, new trackers or models.

## Acceptance criteria fixed before implementation

| ID | Given / when / then | Check / evidence | Result |
|---|---|---|---|
| AC01 | A contributor using any model/tool can find a single canonical playbook from repository entry points. | Root README/AGENTS/rules links and thin pointers. | VERIFIED |
| AC02 | Before editing, the playbook directs checkout verification, rules/checklist, current parent acceptance, story and separate ADR-aligned design readiness. | Read order, links and bootstrap text. | VERIFIED |
| AC03 | Execution preserves agnostic ownership, configuration, safety, TUI, scoped testing and accurate completion requirements without copying/replacing policy. | Compare playbook with rules and current workflows. | VERIFIED |
| AC04 | A handoff records current story/design, HEAD/edits, criterion/gate evidence, actual running processes, decisions and next step; another tool resumes rather than repeats blindly. | Explicit handoff/resume protocol. | VERIFIED |
| AC05 | No guarantee of automatic agent compliance, client autoload, CI enforcement or background resumption is claimed. | Capability/verification limits and manual bootstrap guidance. | VERIFIED |
| AC06 | Private data, unrelated edits and authorization boundaries remain protected; multiple tools do not imply permission for parallel conflicting edits or external disclosure. | Security/collaboration instructions. | VERIFIED |
| AC07 | All concrete navigation links, story/design AC mapping, Markdown whitespace and staged scope validate; only scoped documents are privately delivered. | Documentation gate; no runtime tests necessary. | VERIFIED |

## Ownership, risk and verification

Repository contributor documentation; no vendor SDK, runtime port, dependency or
data-format change. Reuse rules as authority and existing story/design/roadmap
records. Risks: duplicated drifting policies, assumed autoload, unsafe provider
disclosure, stale handoff and cross-agent scope expansion.

Gate: concrete local links, required playbook sections, reciprocal story/design
references, seven AC mappings, pointer destinations, bootstrap completeness,
UTF-8/whitespace and staged-file scope. Runtime/Cargo/Docker/platform/UI gates N/A:
no executable behavior, settings or operator screens change.

## Execution and closure

AC01–AC02: canonical playbook linked from README/AGENTS/rules and three thin tool
pointers; startup/bootstrap require checkout, checklist, parent acceptance and
Ready story/design. AC03: compared execution/closure with rules and checklist;
no configuration/adapter/safety contract replaced. AC04: handoff specifies Git,
owned edits, AC/gates, actual job IDs, baseline evidence and next action; receivers
verify before reuse. AC05–AC06: manual loading and no automation guarantees;
privacy, authorization and disjoint ownership explicitly retained. AC07: Python
local-link, UTF-8 and whitespace checks passed for all nine files; seven story ACs
map to seven design rows. Final staged scope/whitespace checked before commit.

| Mandatory gate | Result / evidence |
|---|---|
| Scope and ownership | PASS: verified private main; nine documentation files only; settings.rs and local-demo.ps1 preserved and excluded. |
| Agnosticism and coupling | PASS: tool-neutral workflow and thin pointers; no domain/adapter/composition dependencies changed; ADR 0001 retained. |
| Configuration | N/A: no settings, tunables or production literals changed. |
| Adapter extensibility | N/A: no adapter-host/setup implementation changed; existing acceptance contract retained. |
| Reuse | PASS: links existing rules/checklist/story/design/roadmaps instead of duplicate policy or new mechanisms. |
| Operator outcome and TUI | PASS for contributor workflow: root entry links reach playbook and templates; runtime UI N/A, no screens changed. |
| Safety and compatibility | PASS: instructions retain WAL/approval/readback and preservation; no runtime/data formats changed. |
| Security and resource bounds | PASS: explicit private-data/authorization/handoff ownership review; runtime resource tests N/A. |
| Verification | PASS: nine-file local-link/UTF-8/whitespace and AC traceability checks; runtime/Cargo/Docker/client-autoload tests N/A to docs scope. |
| Documentation and delivery | PASS for document review; containing commit/private push verified at closure. No release tag warranted. |

The containing commit and verified private push establish delivery without an
administrative follow-up. Actual client autoload, automated enforcement and runtime
qualification are not claimed. No running background job belongs to this pass.
