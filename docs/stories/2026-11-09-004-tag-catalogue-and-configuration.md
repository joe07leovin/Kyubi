# PASS-2026-11-09-004 — Configure: tag catalogue and configuration

Status: Awaiting approval; r1, not implemented.
Parent: [002](2026-11-09-002-web-operator-workspace.md), full WEB01–WEB12 and rules
configuration/plug-and-play contracts. Design: [004 r1](../designs/2026-11-09-004-tag-catalogue-and-configuration.md).
Approval evidence: none. Baseline/protected work recorded by parent.

## Outcome and scope

As an operator I use Configure (F1) to manage connections, find/select thousands
of tags, review their approved meaning and activate an exact revision. Existing
table and mapping bundle are foundations; full indexed catalogue/TQL is new work.
Depends on setup 003 and approved-schema capability from Model 008. Includes
publisher configuration by declared capability, not a fixed MQTT-only form.

| ID | Given / when / then | Required evidence; result |
|---|---|---|
| CFG01 | Increasing tag/source cardinality, update rate, payload size and long names → search/filter/sort and bounded virtualized table respond without whole-catalogue DOM/client/WAL loading; stable identities survive page changes. The observed workspace size is a baseline, not a cap. | Actual indexed service + varied workload/resource traces and explicit capacity refusal/recovery; Pending. |
| CFG02 | Text or versioned TQL entered → valid expressions return bounded indexed results; invalid syntax/unknown fields show location and suggestions; raw SQL is never executed. | Parser/parameterized-query/stale-cursor cases; Pending. |
| CFG03 | Select across searches → total/visible/hidden scope is explicit; clear works; bulk edit previews exact affected IDs and expected revisions, not a changing query. | Cross-page/filter, duplicate/stale bulk cases; Pending. |
| CFG04 | Approved company schema selected → required fields validate inline, multi-edit retains work and raw names remain; no silent ISA default. | Model import/map/CAS/reopen, invalid schema and field drift; Pending. |
| CFG05 | Save then activate → draft, desired and active revisions are distinct; non-default file/UI settings reach consumers; failed/stale activation preserves prior active snapshot. | Real source/sealed readings and activation evidence; Pending. |

```mermaid
flowchart LR
    SCHEMA["Model: approved schema"] --> EDIT["Configure: selection and bulk mapping"]
    QUERY["Rust indexed catalogue and TQL"] --> EDIT
    EDIT --> DRAFT["Saved revision-bound draft"]
    DRAFT --> APPLY["Reviewed activation; existing authority"]
    APPLY --> EVIDENCE["Operate / Inspect: actual evidence"]
```

Ownership: Rust parser/planner/index and revisions; React bounded view/selection;
adapters provide searchable capabilities, not hardcoded UI schemas. Catalogue
index is derived and recoverable, not audit authority. No new WAL writer or live
value query by WAL scan. No-inline virtualization must pass dependency/source/DOM
checks. TQL defaults/budgets/debounce/page caps are declared settings; no policy in
SCSS. Safety: selection does not authorize writes; preserve mapping/history/data.

Scoped gate: parser/index selection/CAS regression, non-default settings, original
connection→selection→mapping→activation browser flow across declared workloads. Measure
affected tasks, not the entire frontend or Rust workspace. No tests run in this
design pass. CFG01–05 Pending; parent and configuration closure remain unfinished.
