# DESIGN-PASS-2026-11-08-005 — Traceable context scope and diagram review gate

Status: As-built verified; delivery evidence in linked story

Story: [PASS-2026-11-08-005](../stories/2026-11-08-005-context-and-diagrams.md).
Author self-review, 2026-11-08, private main 6212ade. No independent review claimed.

## ADR conformance and current evidence

| Reference | Constraint / application |
|---|---|
| [ADR 0030](../adr/0030-business-workspace-and-actions.md) | Business actions remain distinct from observation and require review/ownership/independent readback. Required product capability does not authorize writes by default. |
| [ADR 0017](../adr/0017-ontology-inheritance.md) | Model bindings, ontology rules and proposed evidence are distinct; suggestions do not silently edit approved truth. |
| [Business context requirements](../business-relationships-and-documents.md) | Scoped assets/events, versioned document anchors, issue confidence, access checks and provenance. Reuse in README graph, not new storage/ML architecture. |
| [Rules](../../rules.md) and current explicit request | Technical diagrams become mandatory; older design-guide/template wording allowing absence is replaced. No claim of automated enforcement. |

No new ADR: this clarifies accepted product direction and contributor presentation,
not a new runtime mechanism, architecture choice or ML algorithm.

## Design and ownership

README leads with traceable operational context and governed two-way execution,
using Context as a Service as offering language without assuming SaaS/cloud.
Add a target context graph: sealed observations, actual asset/process model,
ontology meaning, versioned documents and business feedback feed reviewed context;
model-assisted proposals require review; actions require independent approval and
readback. State current-versus-planned and keep current implementation limits.

```mermaid
flowchart LR
    REQUIRE["Required product capabilities"] --> README["README: scope and target context graph"]
    POLICY["rules.md: mandatory explanatory diagram"] --> ENTRY["AGENTS / AI playbook / checklist"]
    POLICY --> TEMPLATE["Technical design guide and template"]
    README --> REVIEW["Source/requirement and local document checks"]
    TEMPLATE --> REVIEW
```

Rules define the scope (ADRs, designs, architecture/interface/configuration/security/
deployment/technical guides), diagram types and quality/verification. Existing docs
remain subject to the requirement; omissions are visible unfinished documentation,
not retroactive evidence of compliant history. New/edited technical docs must meet
the gate before their pass closes. The current pass changes the instruction workflow
and README; it does not claim to retrofit every unrelated historical file.

Use Mermaid by default; sequence/state/relationship/component diagrams or clear
text diagrams when appropriate. Explain nodes/arrows/ownership and present/planned
state with adjacent prose and source/ADR links. No empty generic graph, external
rendering service, added dependency or mandatory particular tool. Distinguish local
structure review from actual renderer verification. Update diagrams with behavior.

## Alternatives / traceability

Full historical rewrite in this product/instruction pass risks scope/accuracy and
false retrospective review; retain actual gap instead. Optional/N/A diagrams violate
the new request and are removed. A CI/plugin enforcement engine is outside scope.
Reusing existing rules/templates avoids another tracker or policy authority.

| AC | Implementation and check |
|---|---|
| AC01 | README required product scope versus implementation/activation. |
| AC02 | Target context graph and evidence/review semantics. |
| AC03 | Rules and linked contributor/template gates, optional exception removed. |
| AC04 | Diagram quality/maintenance rules and honest older-doc coverage. |
| AC05 | Local link/encoding/whitespace/graph structure/scope checks, private delivery. |

No runtime/configuration/format/data/security-material/UI change. Core/adapters/
composition boundaries stay intact. Docs-only gate; no Cargo/Docker/platform tests.

## As-built

Implemented nine planned documentation files, including this story/design pair.
README now commits to Context as a Service with governed two-way execution and a
labelled target-context/feedback graph, retaining honest implementation limits.
Rules and linked entry/checklist/design guidance make explanatory diagrams
mandatory and remove the old optional/N/A exception. No architecture/ADR/runtime
change or implementation-order change. Five ACs verified in the story.
Local checks: 105 concrete file/anchor links, UTF-8/whitespace and eight graph
structures. Template placeholder excluded after diagnosing initial false failure.
Actual graphical rendering and repository-wide older-document backfill are not
claimed; designs 002/003/004 are known missing examples. Existing historical
reviews remain intact. Author self-review only; no material design deviation.
