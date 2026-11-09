# DESIGN-005 — Operate and truthful status, r1

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Story: [005](../stories/2026-11-09-005-runtime-operations.md).
Inherits [002 architecture/contracts](2026-11-09-002-web-operator-workspace.md).
No code or approval evidence; proposed extension only.

Reuse [StatusRead](../../crates/kyubi-core/src/operations.rs) and
[operations composition](../../crates/kyubi-bin/src/operations.rs), including real
storage evidence. ADR 0025 says samples are neither audit nor proof of process
liveness; 0035 distinguishes WAL logical share from filesystem usage. Preserve
their schemas/optional fields and authority. 0036 proposes the web presentation.

```mermaid
flowchart TD
    SAMPLE["Existing status snapshot with independent timestamps"] --> SERVICE["Bounded Rust read / redaction / validation"]
    SERVICE --> CACHE["One browser server-state cache by workspace"]
    CACHE --> SUMMARY["Operate: phase / freshness / revision / delivery"]
    CACHE --> TRENDS["Measured rates only; explicit units and windows"]
    CACHE --> DETAILS["Selected connection details on demand"]
```

Maintain observed phase and age separately. Show timestamps/source per metric;
null/unsupported/stale differ. Session Up in an old sample is historical evidence.
Source-delivered, WAL-sealed and publisher-acknowledged counters have distinct
names; rate deltas need compatible epochs and elapsed time. No maximum→p95 claim.
Business polls show authenticated empty success as idle, not disconnected.

Only genuinely useful top-level signals remain prominent; connection table and
selected detail provide diagnostics. Read/write labels distinguish read requests,
WAL writes and device/business commands. Domain accent is theme-backed and paired
with words/icons. Responsive views retain identity/unit/freshness before optional
engineering columns. No permanent empty frame or wall of dim status paragraphs.

One cancellable bounded request per view generation; shared cache deduplicates,
backoff follows declared policy, leaving a route stops unnecessary refresh. Counter
history is bounded; no per-sample audit append or unbounded browser retention.
Status reads cannot block collection. No new endpoint may expose credentials.

OPS01 → validated status DTO; OPS02 → capability-labelled connection rows;
OPS03 → measured series; OPS04 → cancellation/cache lifecycle. Reject animated
placeholder charts, fallback zeros and browser-only health inference. Missing
active-revision or delivery instrumentation is backend work, not guessed UI data.
Before implementation-ready: fix transport DTO/redaction and per-metric evidence
availability; declare snapshot/cache/poll budgets from owners. Story defines the
focused gate. Diagram structure reviewed; rendering and actual flows Pending.

## As-built review checkpoint

This workspace now has an executable first review projection in the common web
shell. The [parent as-built design](2026-11-09-002-web-operator-workspace.md#as-built-first-executable-review-slice)
records actual ownership, security, policy, native ports and limitations. The
child-specific proposed diagram and acceptance still describe the complete
required outcome; a rendered page is not completion of those remaining flows.
