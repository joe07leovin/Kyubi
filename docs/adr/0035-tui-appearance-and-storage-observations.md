# ADR 0035: Appearance authority and measured storage

Status: Accepted; implemented with scoped evidence in PASS-009. Date: 2026-11-08.

Approval: user “makes sense continue”, responding to explicit design r2 / ADR
0035 approval question on 2026-11-08. Implementation/evidence remain in PASS-009.

Story: [PASS-009](../stories/2026-11-08-009-tui-visual-contract.md).
Specification: [design r2](../designs/2026-11-08-009-tui-visual-contract.md).
Amends appearance/observability boundaries of [0025](0025-operations-snapshots.md),
[0026](0026-operate-tui.md), [0027](0027-unified-terminal.md) and clarifies the
separate file authority retained by [0033](0033-local-runtime-policy.md).
Their safety, boundedness and read-only requirements remain binding.

## Context and proposed decision

S1–S8 requires common visual components, file/F1 appearance editing and real
storage measurements. Existing status lacks capacity; the file-owned theme lacks
F1 parity. Fake percentages, competing stores and rendering-time I/O are rejected.

Keep workspace `tui.toml` authoritative. Reuse settings declarations/forms and
filesystem lease, bounded reads and atomic publication. Add terminal-reopen
activation. Review binds exact candidate and expected file state; cooperating
writers honor the lease. Arbitrary external editors are not transactionally
controlled. The supported file-candidate path shares F1 validation/update logic.
Legacy files preserve branding/domain colors with documented interpretation of
missing semantic tokens. Invalid files fail visibly. Appearance saves do not
activate collection configuration or restart the collector.

Add optional storage evidence to operations-v1, with compatibility tests and
independent timestamps. Reuse the monitor and captured sampling/freshness policies
with one bounded storage worker; never wait from ingestion/status capture/input/
quit. Infrastructure measures the configured WAL volume with existing Windows
filesystem APIs and safe Unix rustix wrappers. The direct target-specific rustix
1.1.6 dependency is proposed because no existing project capacity function exists;
the version is already locked. No service or new unsafe Unix FFI is required.

Use checked published WAL segment-length accounting, not directory traversal or
persisted-format changes. Disk used/total and WAL segment bytes/volume total are
distinct labelled gauges, never quota claims. Caller-available bytes are separate
from filesystem free bytes. Measurements and colors attest neither WAL integrity,
process liveness, permissions, regulatory compliance nor independent readback.

```mermaid
flowchart LR
    FILE["tui.toml: appearance authority"] --> EDIT["Shared validated file/F1 review and update"]
    EDIT --> SNAP["Captured appearance after reopen"]
    FS["Filesystem adapter: configured volume"] --> WORK["One bounded storage worker"]
    WAL["Published WAL segment lengths"] --> CACHE["Existing operations cache; optional storage"]
    WORK --> CACHE
    SNAP --> UI["All six workspaces: shared visual components"]
    CACHE -->|"StatusRead; age and uncertainty retained"| UI
```

Extensions are proposed. UI gains no filesystem dependency or audit writer.
Diagram structure reviewed; rendered preview not inspected.

## Consequences, alternatives and acceptance

Retaining file authority avoids a second store; leases cannot control arbitrary
external editors. Additive observations need compatibility tests. A blocked
filesystem may stall one worker but cannot spawn replacements or block shutdown.
Network/cloud mounts depend on actual platform support; unknown capacity must not
be replaced with the system disk. Logical WAL bytes are not allocated disk blocks.

Reject a new TUI framework, fake ratios, recursive hot-path scans and routing
appearance changes into collector activation. Verify story AC01–AC11, especially
file/F1 non-default/stale cases, corrupt input, old-cache compatibility, actual
native measurements, external path selection, blocked-probe responsiveness,
ASCII/NO_COLOR and preserved approvals/drafts. This proposal is not evidence of
implementation, hardware/platform qualification or automatic tool enforcement.
