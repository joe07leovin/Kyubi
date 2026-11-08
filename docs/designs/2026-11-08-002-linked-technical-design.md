# DESIGN-PASS-2026-11-08-002 — ADR-linked technical design before implementation

Status: As-built verified; see linked story for delivery evidence

Story: [PASS-2026-11-08-002](../stories/2026-11-08-002-linked-technical-design.md).
Baseline: main c870abe, private joe07leovin/Kyubi, 2026-11-08.
Design review: author self-check against the cited requirements and ADR; no human
approval, runtime qualification or automated enforcement is implied.

## Problem and current behavior

The current workflow requires a story, acceptance criteria and checklist, but
technical choices and ADR conformance can remain scattered through the story or
chat. New contributors need a separate, discoverable explanation before editing.

Outcome: every new story links its own concise technical design under docs/designs,
with a backlink and explicit ADR/acceptance traceability. Historical completed
stories are not rewritten to claim they followed a requirement introduced later.

## ADR conformance and decisions

| Reference / status | Applicable constraint | Application / conformance | Evidence or decision needed |
|---|---|---|---|
| [ADR 0001 — Accepted, with amendments](../adr/0001-hexagonal-architecture.md) | Domain/ports are neutral; I/O and protocol behavior stay outside core; composition wires implementations. | Conforms: require future designs to identify ownership/dependency direction; this pass changes only contributor documents. No runtime dependency/port changes. | Inspect checklist and design-template ownership/ADR sections. |
| [rules.md](../../rules.md) and current user request | Story before implementation, complete acceptance, scoped verification; separate design linked to story and applicable ADRs. | Add the design gate to existing instructions without weakening configuration/adapter contracts or adding routine approval. | Inspect AGENTS/rules/story/checklist links and Ready condition. |

New ADR: not required for this pass. It introduces a contributor-documentation
workflow, not a new runtime architecture decision or a change to ADR 0001.
The technical design is not an ADR and cannot silently supersede one.

## Proposed design and ownership

- docs/stories remains the outcome, acceptance and execution-evidence record.
- docs/designs contains separate story-specific technical designs and a template.
  Matching filenames/IDs and mutual relative links make the pair discoverable.
- The design template records current behavior, ADR constraints, alternatives,
  proposed ownership/contracts/flow, compatibility/configuration/security/resource/
  UX effects, implementation sequence, acceptance/test mapping and as-built changes.
- AGENTS.md and rules.md require both documents before implementation; the common
  checklist and story template point to the same gate. rules.md remains policy
  authority, ADRs remain architecture-decision records, and neither document is a
  duplicate milestone tracker.
- A material architecture change needs a linked new/superseding ADR proposal and
  resolution of any required decision before dependent code. Routine conforming
  work proceeds within existing authorization. Current user requirements take
  precedence over older guidance; discrepancies remain explicit rather than hidden.

No runtime API, data model, WAL, configuration, credentials, storage location,
operator TUI, process lifecycle or deployment change. The workflow is equally
applicable across protocols, vendors, languages and supported platforms.

## Alternatives and trade-offs

| Alternative | Decision and reason |
|---|---|
| Put all design in the story | Rejected: user explicitly requires a separate linked document; acceptance/evidence and technical explanation have different purposes. |
| Require a new ADR for every fix | Rejected: ADRs record material decisions; a conforming fix still needs a design but not an invented architecture change. |
| Add a new tracker, service or CI hook | Rejected: unnecessary for the requested documentation gate; do not claim automated enforcement. |
| Use only an unreviewed link to an old feature design | Rejected: every story needs a current story-specific design/ADR/AC mapping. Reuse mechanisms and link parent designs rather than copy them. |

## Implementation and acceptance traceability

| Story criterion | Design element / expected files | Verification |
|---|---|---|
| AC01 | Mutual links for each story/design; separate folder and matching template. | Resolve local links and inspect this pair. |
| AC02 | ADR conformance matrix with constraints, impact and evidence; explicit no-ADR rationale where justified. | Template and this ADR 0001 mapping. |
| AC03 | Contributor-facing technical sections and implementation sequence. | Required-heading checks; no empty example content. |
| AC04 | ADR gap/conflict and material-decision workflow before dependent edits. | Compare rules, folder guidance and checklist. |
| AC05 | AC → component/contract → test/evidence table and as-built section. | Inspect template/example and story closure. |
| AC06 | Story plus design Ready before implementation; no new routine approval. | Check both entry points and lifecycle text. |
| AC07 | Documentation-only scope with preserved user files. | Links/structure/whitespace/staged scope; private commit/push. |

Implementation sequence: create this design/contract first; add folder guidance
and template; update existing workflow entry points; validate document structure
and links; record evidence/as-built scope; commit and verify private delivery.

## Verification, rollout and recovery

Document/link/coverage/whitespace/scope checks only. Cargo, Docker, manual terminal,
WAL/hardware and deployment gates are N/A because runtime behavior is unchanged.
Rollout is the private repository documentation update. New work follows the new
gate; existing in-progress work adds a truthful current design before further
implementation, without inventing prior review. An incorrect document can be
corrected in a scoped documentation commit; never rewrite old audit history.

## As-built review

Implemented the nine-document scope in the linked story: mandatory workflow entry
points, story/template links, separate designs folder/template and example pair.
No design deviation or runtime change. ADR 0001 conformance remains unchanged;
no ADR was added or rewritten. Concrete links, template coverage and all seven
AC mappings passed local validation. See the linked story for gate/criterion
results and the containing commit for delivered source. No manual runtime,
platform/hardware, automated-enforcement or invented reviewer approval claimed.
