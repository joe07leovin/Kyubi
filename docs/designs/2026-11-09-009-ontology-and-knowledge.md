# DESIGN-009 — Ontology and documentary context, r1

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Story: [009](../stories/2026-11-09-009-ontology-and-knowledge.md).
Inherits [002 architecture/ADR/security/theme](2026-11-09-002-web-operator-workspace.md).
Depends on [008 Model](2026-11-09-008-context-model.md). No approval or implementation.

## Ownership, evidence and contracts

Parent context: [business relationships and documents](../business-relationships-and-documents.md)
and [schema workflow](../business-schema-workflow.md) remain binding.
The [current shell](../../crates/kyubi-tui/src/shell.rs) links reference browsers;
the full reviewed knowledge lifecycle is proposed. Reuse exact evidence refs and
revision mechanisms; no second payload/audit store. A shared relationship service
owns typed subject/predicate/object IDs, scope, schema/meaning revision, reviewer
and evidence references. Ontology owns definitions, predicates and allowed types;
Model owns actual asset/event/relationship instances referring to those definitions.
This shared service must preserve that distinction, not put every instance into an
ontology vocabulary. Adapters provide original resource identity/metadata,
not UI-specific graph objects. Document I/O is infrastructure behind an authorized
port. No protocol, vendor, OS or cloud location assumption enters semantic types.

```mermaid
flowchart TD
    MODEL["Stable approved Model IDs"] --> REL["Proposed typed relationship / definition service"]
    WAL["Original sealed observation refs"] --> REL
    DOC["Authorized versioned document refs"] --> REL
    REL --> REVIEW["Candidate / impact / explicit revision review"]
    REVIEW --> VERSION["Approved meaning with provenance"]
    VERSION --> TABLE["Accessible definition and relationship tables"]
    VERSION --> GRAPH["Bounded selected-neighbourhood graph"]
    TABLE --> LINKS["Configure / Business / Inspect evidence navigation"]
```

Graph is an explanatory view, not a pipeline editor; table is equally functional.
Limit neighbourhood expansion/depth/results and retain filters/context during
navigation. Semantic colours/type/spacing come only from central theme; dependency
cannot inject inline positioning styles. Unsupported graph rendering uses the
table; it must not block access to meaning/evidence.

Definitions, instance relationships, known-issue records and document citations
are different typed concepts. Candidate, approved, superseded and invalidated states
are explicit. Known issue is reviewed knowledge with applicability/evidence, not a
prediction from a sensor value. Imported or future model-generated suggestions
have provenance and never approve themselves. Schema/meaning changes do not alter
source evidence, collection activation or command permissions implicitly.

Documents retain original locator, identity/version/digest where available, owner,
access scope and precise citation. External document mutation/missing access is
visible, not silently substituted. Local files use authorized roots; no arbitrary
path traversal or browser-supplied filesystem reads. Retrieved text is untrusted
data, never tool instructions; safe preview prevents active content/scripts.
Full-text extraction/OCR/upload formats require explicit bounded designs before
adoption. Store references first; do not promise every manual can be parsed.

ADR 0001 applies to ports; 0028 governs exact chain refs; 0030 forbids inferred
equipment links and automatic ontology authorization; 0033 provides revision
precedent without defining this new store. 0036 proposes presentation change.
Reject a giant force-directed graph, name-only matching, document blobs in the WAL
without an approved format, and ML scope expansion. Concrete repository/migration,
relation vocabulary, document authorization and activation consumers must be settled
before coding. Any new persistence ADR is proposed first, not assumed accepted.

ONT01 → bounded explorer/table; ONT02 → typed review/provenance; ONT03 → authorized
document refs; ONT04 → impact/history and immutable originals. Use story's narrow
gate. No new settings values or live data read now. Diagram structure reviewed;
rendered/browser, data migration and security qualification remain Pending.

## As-built review checkpoint

This workspace now has an executable first review projection in the common web
shell. The [parent as-built design](2026-11-09-002-web-operator-workspace.md#as-built-first-executable-review-slice)
records actual ownership, security, policy, native ports and limitations. The
child-specific proposed diagram and acceptance still describe the complete
required outcome; a rendered page is not completion of those remaining flows.
