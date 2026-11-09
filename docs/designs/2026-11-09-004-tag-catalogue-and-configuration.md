# DESIGN-004 — Configure and indexed tag queries, r1

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Story: [004](../stories/2026-11-09-004-tag-catalogue-and-configuration.md).
Inherits [002 architecture/ADR/theme/security](2026-11-09-002-web-operator-workspace.md).
Dependencies: [setup](2026-11-09-003-connection-setup.md), [Model schema](2026-11-09-008-context-model.md).
Approved r1; see the parent as-built record for current implementation and remaining acceptance.

## Current evidence and designed boundary

[Workspace](../../crates/kyubi-bin/src/workspace.rs) owns existing mapping/collection
operations. [WorkspaceIo](../../crates/kyubi-core/src/ports.rs) is the current UI
boundary. Neither proves an indexed service or language-neutral installed host.
Add a Rust catalogue query port and derived infrastructure index only after
concrete schema/identity/rebuild contracts are approved. Reuse existing embedded
database infrastructure where suitable; no external search service or second
settings authority. Verify index implementation/query plans instead of claiming
B+ tree or constant-time search from a library name.

```mermaid
flowchart LR
    DECL["Adapters: typed metadata and stable source IDs"] --> CAT["Revisioned derived catalogue index"]
    SEARCH["React text / filter chips / optional TQL"] --> PARSE["Rust parser and validated query AST"]
    PARSE --> CAT
    CAT -->|"bounded page + opaque snapshot cursor"| TABLE["Theme-only virtualized table"]
    TABLE -->|"exact identities + expected revisions"| REVIEW["Existing mapping/collection review and activation"]
    MODEL["Approved Model schema"] --> REVIEW
```

## Query and selection contract

TQL v1 proposal: text, declared field comparisons, quoted values, bounded wildcard,
AND/OR/NOT and parentheses; documented precedence, escaping, case/unit semantics,
depth/term/cost budgets. No scripts/joins/SQL passthrough. Field registry comes
from approved model and adapter capabilities. Reject unsupported operators with
useful diagnostics; parameterize values and allowlist identifiers in the index.
Wildcard index support must be measured; reject expensive forms instead of hiding
a full scan. Saved expressions retain language/schema version and review drift.

Catalogue metadata is distinct from latest observations. Quality/value/freshness
filters need a separately bounded latest-observation projection; absent/stale is
unknown, not zero. These filters stay unavailable until backed by real evidence.
Historical WAL filtering belongs to Inspect, not this parser's implicit scope.

Stable sort includes unique ID; cursor binds workspace/catalogue revision and
query digest. Mutation or rebuild invalidates old cursors visibly. Query and
selection counts name their scope. Select-all matches captures an exact bounded
revision-bound selection handle on the server, not an unbounded browser ID array;
stale/drift re-review required before bulk mutation. Support clear/unselect and
hidden selection count. Avoid displaying checkbox selection as collection enabled.

## Mapping, activation, styling and decisions

One typed field editor supports multiple edits and inline errors. Schema selection
is explicit from Model; provenance/units/required fields are visible. Save retains
draft; review captures exact target IDs, changes and expected base; activation
records independent runtime result. No generated suggestions silently become fact.
Publisher changes follow declared egress capabilities and the same honest lifecycle.

ADR 0033/0035 authority and 0027 retained drafts remain; 0028 evidence is reused
without scanning WAL for catalogue search. Proposed 0036 changes only interface.
Reject whole-catalogue client payloads, handwritten vendor branches and a SQL editor.
Parent's finite-class no-inline table design is required; variable row heights and
unrestricted resizing are not implicitly approved. All styling uses central tokens.

Before implementation-ready: approve catalogue/index lifecycle and migration,
v1 grammar/error DTO, capabilities/field types, bounded selection handle and exact
query/memory budgets; model schema preconditions must exist. Rebuild is cancellable
and never rewrites raw evidence; missing index shows rebuilding/unavailable.
CFG01–05 map respectively to catalogue, parser, selection, schema editor and review
services. Apply the story's focused gate, including stale/rebuild/empty/cancel.
Current result: design only, diagram structure checked; render and runtime Pending.

Catalogue size and update throughput are independent workload dimensions. The
browser fetches bounded metadata pages and separately bounded latest-value batches
for visible/selected IDs; it does not subscribe to every tag just to show a list.
Latest-value display may coalesce intermediate paints with explicit sample age;
that must never discard durable source/audit events or misrepresent complete history.
Index catch-up and overload remain visible. Vary source count, tag count, event
rate, payload size, selection size and churn in focused acceptance workloads.
Declare tested capacity and configurable resource budgets per deployment profile;
no fixed product tag-count assumption or unlimited-scale claim.

## As-built review checkpoint

This workspace now has an executable first review projection in the common web
shell. The [parent as-built design](2026-11-09-002-web-operator-workspace.md#as-built-first-executable-review-slice)
records actual ownership, security, policy, native ports and limitations. The
child-specific proposed diagram and acceptance still describe the complete
required outcome; a rendered page is not completion of those remaining flows.
