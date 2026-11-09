# DESIGN-006 — Inspect and indexed evidence, r1

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Story: [006](../stories/2026-11-09-006-evidence-explorer.md).
Inherits [002 architecture/ADR/security/theme](2026-11-09-002-web-operator-workspace.md).
Approved r1; current evidence-view implementation and limits are recorded in the parent.

Reuse [EvidenceRead](../../crates/kyubi-core/src/inspect.rs) and
[inspection adapter](../../crates/kyubi-bin/src/inspect.rs). ADR 0028 already bounds
original paging and distinguishes unavailable from damaged evidence. Its current
session-local business index is not persistent general search. 0033 inspection
budgets remain authoritative. Proposed 0036 does not change WAL encoding.

```mermaid
flowchart LR
    WAL["Original immutable chains; acknowledged heads"] --> PROJECT["Proposed bounded incremental indexer"]
    PROJECT --> IDX["Derived index: chain/ref/metadata + watermark"]
    FILTER["Inspect source / time / kind / command filters"] --> IDX
    IDX -->|"candidate refs"| VERIFY["Existing detached WAL reader"]
    VERIFY --> UI["Typed evidence details and cross-chain links"]
```

Index checkpoints bind acknowledged sequence and hash per chain. A restart or
hash mismatch rebuilds/refuses the projection without repairing raw logs. Queries
return indexed-through and actual head so lag is visible. Original reads validate
returned records; no index result alone becomes audit proof. Use existing embedded
storage if suitable, with bounded index growth/rebuild/retention policy explicitly
designed before implementation; don't introduce a search cluster.

Distinguish catalogue TQL (Configure) from evidence predicates (Inspect). Reuse a
parser only where typed contracts genuinely align; do not claim one syntax queries
every store. Filter sparse chains without operator PgDn fishing; bounded jobs may
progress toward results and can be cancelled. No hidden unbounded scan on keystroke.
Resolve exact log identity/ref and reject foreign references; do not map current
semantics onto original evidence silently. Gap causes and recovery are facts only
if recorded. Technical export is explicit, bounded and access-controlled.

EVD01 → projection/query; EVD02 → typed detail/timeline; EVD03 → read/link/cancel;
EVD04 → gap/recovery evidence. Unknown type displays safe metadata and explicit
unsupported decoding, not raw JSON as the default. Large payloads stay bounded.
Read workers stay outside input paths; only a current generation replaces a page.

Alternatives rejected: browser WAL parsing, rescanning on every filter, and calling
an index cryptographic verification. Before implementation-ready: approve index
schema/version/migration, cost/disk budgets, retention watermark and transport DTOs.
Story fixes narrow tests; code/format/platform qualification Pending. Diagram
structure reviewed against ownership; Mermaid rendering not inspected.

## As-built review checkpoint

This workspace now has an executable first review projection in the common web
shell. The [parent as-built design](2026-11-09-002-web-operator-workspace.md#as-built-first-executable-review-slice)
records actual ownership, security, policy, native ports and limitations. The
child-specific proposed diagram and acceptance still describe the complete
required outcome; a rendered page is not completion of those remaining flows.
