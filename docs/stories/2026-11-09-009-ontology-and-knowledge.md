# PASS-2026-11-09-009 — Ontology: meaning, relationships and knowledge

Status: Awaiting approval; r1 proposal, no implementation approval evidence.
Parent: [002](2026-11-09-002-web-operator-workspace.md), complete WEB01–WEB12 applies.
Design: [009 r1](../designs/2026-11-09-009-ontology-and-knowledge.md).
Depends on stable Model IDs and original evidence links. Baseline/state in parent.

As an operator I use Ontology (F6) to understand reviewed meanings and how assets,
signals, business resources, known issues and documents relate without guessing
from names. This is context/evidence work, not predictive maintenance or an ML
implementation. Existing reference pages do not establish this full capability.

| ID | Given / when / then | Required evidence; result |
|---|---|---|
| ONT01 | An entity selected → show bounded useful relationships, definitions and provenance, with table alternative to graph; originals and proposals are distinct. | Typed cross-view references and keyboard/table workflow; Pending. |
| ONT02 | A relationship/known-issue definition proposed → explicit scope, evidence, actor and revision review required; no name-based automatic link or classifier authority. | Draft/review/stale/CAS/reopen and unsupported link cases; Pending. |
| ONT03 | Manual/paper trail attached → display source, version, location/page reference and access status; untrusted content cannot instruct execution or grant access. | Bounded document/reference workflow, denied/missing/changed resource; Pending. |
| ONT04 | Approved meaning revised → impact and prior revisions remain visible in Configure/Business; evidence unchanged and write policy independent. | Original record/digest unchanged plus cross-view impact; Pending. |

```mermaid
flowchart LR
    MODEL["Model entity/field IDs"] --> PROPOSAL["Meaning and relationship candidates"]
    EVIDENCE["Original readings / business / document refs"] --> PROPOSAL
    PROPOSAL --> REVIEW["Explicit provenance and revision review"]
    REVIEW --> ONTOLOGY["Approved definitions and relationships"]
    ONTOLOGY --> VIEWS["Context links across all workspaces"]
```

Rust owns typed relationships/reviews/access; UI renders selected neighbourhood
and table fallback using theme-backed styles, no workflow canvas. Document indexes
are derived; audit/original provenance is retained. Budgets/path policy/access refs
are settings, not hardcoded local folders. Gate: bounded relation review and link
authorization plus one document and cross-view evidence workflow, not full graph/ML
suite. ONT01–04 Pending. No runtime change or document ingestion in this pass.
Diagram structure reviewed, rendered evidence not claimed.
