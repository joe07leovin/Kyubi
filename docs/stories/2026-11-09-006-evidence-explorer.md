# PASS-2026-11-09-006 — Inspect: evidence explorer

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Full acceptance remains open.
Parent: [002](2026-11-09-002-web-operator-workspace.md), full WEB01–WEB12 retained.
Design: [006 r1](../designs/2026-11-09-006-evidence-explorer.md).
Baseline/state protection follows 002. Read-only original evidence is the scope.

As an operator I use Inspect (F3) to find original readings, gaps and command
evidence, understand their relationships and know the limits of verification.
Existing bounded readers are reusable; persistent business search is not proven.

| ID | Given / when / then | Required evidence; result |
|---|---|---|
| EVD01 | Search a chain/source/time/kind/command → bounded indexed results retain exact chain/ref, timestamps and original typed values. Missing index shows progress/unavailability, not silent repeated WAL scans. | Projection/rebuild/cursor plus sparse query workflow; Pending. |
| EVD02 | Select a record → labelled details/table/timeline and linked originals; no raw JSON in operator view or whole-chain verified badge from one page. | Reading/gap/scalar/business evidence cases; Pending. |
| EVD03 | Follow/back/link across chains → valid identity-scoped refs, cancellable generation and stable page; foreign/missing records handled distinctly. | Missing/foreign/stale/slow-storage regression; Pending. |
| EVD04 | Investigate a gap/loss → show recorded cause/recovery links when available; explicitly unknown cause otherwise, with relevant next investigation step. | Real retained evidence and unknown-cause fixture; Pending. |

```mermaid
flowchart LR
    QUERY["Inspect query"] --> INDEX["Derived chain-scoped evidence index"]
    INDEX --> REFS["Bounded candidate refs"]
    REFS --> READER["Existing verified WAL reader"]
    READER --> VIEW["Typed details and evidence timeline"]
```

No repairs or audit deletion; index is rebuildable and never substitutes for raw
WAL. Budgets follow inspection owner settings; no filesystem paths supplied by
browser. Focused gate: reader/index consistency, typed render and selected normal
search/link flow with failure/cancel; no broad WAL suite by default. All EVD results
Pending; this document changes no index/format/runtime. Diagram structure checked,
rendered preview not inspected; original whole-chain qualification remains separate.

## First executable review slice — current status

The approved implementation now exposes this workspace through the native local
web shell. See the [parent evidence record](2026-11-09-002-web-operator-workspace.md#first-executable-review-slice)
for exact implemented paths, tests and qualification gaps. This child is **not Done**;
its numbered criteria above retain the complete required workflow.
