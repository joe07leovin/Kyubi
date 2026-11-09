# PASS-2026-11-09-005 — Operate: runtime operations

Status: Awaiting approval; r1 proposed. No approval/implementation evidence.
Parent: [002](2026-11-09-002-web-operator-workspace.md); full WEB01–WEB12 applies.
Design: [005 r1](../designs/2026-11-09-005-runtime-operations.md).
Baseline/protected work and full parent contracts are recorded in 002.

As an operator I use Operate (F2) to distinguish current evidence, old samples,
idle connections, polling, delivery backlog and failures without reading log prose.
Reuse StatusRead/measured storage; do not infer health from changing tag values.

| ID | Given / when / then | Required evidence; result |
|---|---|---|
| OPS01 | Fresh/stale/missing observations → show sample age, active revision, WAL head and measured delivery lag with units; unknown is not zero or current Running. | Snapshot compatibility and controlled stale states; Pending. |
| OPS02 | PLC subscription or business poll → common connection list shows actual capability-specific progress/idle/error states and last successful observation. | Two materially different real consumers where sharing claimed; Pending. |
| OPS03 | Trends/gauges displayed → rates derive from real samples, disk/WAL ratios use measured denominators; absent data has no decorative chart. | Independent measurement/readback and counter reset tests; Pending. |
| OPS04 | Disconnect/slow response/tab switch → bounded polling cancels obsolete work, retains correctly labelled prior data, no overlapping polling storm or input stall. | Focused generation/cancel/resource regression; Pending. |

```mermaid
flowchart LR
    EVENTS["Adapter / publisher measured observations"] --> CACHE["Existing bounded status cache"]
    CACHE --> READ["Rust StatusRead service"]
    READ --> VIEW["Operate: freshness and useful trends"]
    VIEW --> DETAIL["On-demand source / delivery / storage evidence"]
```

Read-only scope; any future operational action is a separately governed capability.
Polling/freshness/history window settings retain captured owner policy; theme owns
gauge/typography tokens. No production changes in this pass. Scoped gate: affected
StatusRead compatibility/freshness calculation + one populated and one stale
browser workflow; no broad suite. OPS01–04 Pending. No liveness/soak/regulatory
claim. Structure/link checks only for documentation; rendering uninspected.
