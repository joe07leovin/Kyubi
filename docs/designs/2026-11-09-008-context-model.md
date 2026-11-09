# DESIGN-008 — Model authority and company schemas, r1

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Story: [008](../stories/2026-11-09-008-context-model.md).
Inherits [002 architecture/ADR/configuration/theme](2026-11-09-002-web-operator-workspace.md).
Approved r1; current reference-view implementation does not complete schema editing.

## Current and proposed

[Shell reference browser](../../crates/kyubi-tui/src/shell.rs) exposes Model/Ontology.
Current reference browsing is not proof of custom schema import/approval or field
parity across Configure and Business. Establish a pure typed schema contract and
versioned repository behind domain ports, reusing existing CAS/history mechanisms
where their invariants fit. Do not copy schema requirements into React forms or
make a browser-owned JSON file the authority. Concrete persistence/interchange
needs explicit design completion before coding, including any necessary ADR.

```mermaid
flowchart TD
    FILE["Bounded schema file candidate"] --> VALIDATE["Rust typed validator"]
    FORM["Model UI candidate"] --> VALIDATE
    VALIDATE --> DIFF["Impact and exact-revision review"]
    DIFF --> REPO["Approved immutable model revision"]
    REPO --> CONFIG["Configure: schema-driven editor and validation"]
    REPO --> BUSINESS["Business: scoped custom resource fields"]
    REPO --> ONT["Ontology: stable typed references"]
```

## Schema and authority boundary

Stable model/entity/field IDs are independent of display labels, standards and
location hierarchy. Schema revision carries types, units, cardinality, optional/
required fields, supported constraints, provenance and extension namespaces. ISA-95
and ISA-88 are selectable profiles, not compulsory fields. Vendor fields retain
source scope; company schemas map via explicitly reviewed stable references.
Default suggestions and imported declarations are candidates, not approved facts.

Bound inputs; reject unsupported versions, cycles where forbidden, invalid type/
unit combinations and unsafe expressions. No executable scripts in schemas.
Approval binds exact bytes/typed canonical representation and expected base;
concrete canonicalization/version rules are a preimplementation decision. Schema
authority must not compete with mapping/collection configuration authority.

Impact review shows affected mappings/resources before required/type/delete
changes. Keep history and old meaning accessible. Migration is explicit; no silent
rewrite or fallback to ISA on corrupt/missing store. Startup failure exposes a safe
recovery path without replacing prior records. UI import/CLI file paths share the
same application validator and reviewed update. Schema cannot grant write access.

ADR 0001/0033 supply dependency inversion and revision/captured-consumer precedent,
not automatic approval to create another store. 0030 requires connection-scoped
fields; 0036 proposes web presentation. Reject name-based mapping, arbitrary JSON
editor and standards-only model. Company-owned fields, units and hierarchy drive
the F1 contract; ontology definitions are separate, linked by stable IDs.

MOD01 → import/review; MOD02 → shared field contract consumers; MOD03 → revision
impact/CAS/history; MOD04 → structured explorer. Resolve schema interchange subset,
repository ownership/migration, relationship cardinality and consumer activation
semantics before implementation-ready. Story supplies scoped tests. No model-based
classifier/ML choice is made here. Diagram structural review only; runtime Pending.

## As-built review checkpoint

This workspace now has an executable first review projection in the common web
shell. The [parent as-built design](2026-11-09-002-web-operator-workspace.md#as-built-first-executable-review-slice)
records actual ownership, security, policy, native ports and limitations. The
child-specific proposed diagram and acceptance still describe the complete
required outcome; a rendered page is not completion of those remaining flows.
