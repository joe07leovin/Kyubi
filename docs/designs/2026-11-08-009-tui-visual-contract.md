# DESIGN-PASS-2026-11-08-009 — Shared TUI visual contract

Revision: r2. Status: Approved for implementation, in progress.

R2 resolves the r1 investigation questions in the decision section below.
Explicit revision approval remains required before implementation.

- Story: [PASS-2026-11-08-009](../stories/2026-11-08-009-tui-visual-contract.md).
- Parent: [delivery roadmap](../delivery-roadmap.md),
  [configuration audit](../configuration-audit.md), complete S1–S8 in story AC01–08.
- Prepared 2026-11-08 on main, `eb0475fae1fccfde97d14224ca3bdf0627ecfea4`.
- Approval: user, 2026-11-08, exact response “makes sense continue” to the explicit
  r2/ADR 0035 approval question. Scope: complete S1–S8 and D1/D2 below. Recorded
  before implementation; no tool/agent is exempt from the approved contract.

## Approved R2 decisions

The complete S1–S8 scope and AC01–AC11 remain unchanged. These resolutions add
the concrete authority/measurement design missing from r1. Proposed
[ADR 0035](../adr/0035-tui-appearance-and-storage-observations.md) records the
material extension of 0025/0026 and the appearance boundary under 0033.

### D1 resolution: retain file authority, reuse the common editor

Reuse `ConfigurationSettingsOwner` for pure declaration/read/overlay/changes
and the existing F1 component-settings form. Add terminal-reopen activation;
appearance saving never implies collector restart or collection activation.
Persistence belongs in kyubi-config, with the existing kyubi-fs `FileLease`,
bounded regular-file admission, owner-only protection and atomic rename/sync.
Composition registers/wires the owner and destination; rendering performs no I/O.
Do not route appearance through collection revisions merely to reuse the form.

Bind review to expected file digest or explicit absence, exact candidate bytes
and validation policy. Acquire the file lease, recheck baseline, then publish;
reject conflicts/stale edits without silent rebase. Supported file candidates and
F1 use the same application update action. Arbitrary external editors do not
honor leases: simultaneous unmanaged replacement has no guaranteed CAS and must
be documented honestly. Existing direct edits continue to load on reopen.
Failed validation preserves previous bytes. A failure after rename is an uncertain
local save requiring reread, never an automatic retry or false success.

Reuse all current branding/domain fields and add an optional `[semantic]` table:
`positive`, `caution`, `negative`, `muted`, `text`, `background`. Colors accept
validated RGB triplets (each channel 0–255) or named terminal/default colors.
Missing semantic fields in legacy files use a documented bundled compatibility
interpretation without replacing existing custom branding/domain colors. Export
effective values; provide all fields through F1. Unknown/malformed values fail
visibly. Branding is single-line without controls; empty logo remains valid.
Existing runtime input byte limits bound text/files. `logo_min_width` is columns,
0 through u16::MAX; zero removes the threshold. These limits are format/range
definitions; no new presentation timing/size tuning constants are proposed.
No secret fields, second store or new configuration service. Reopen activates.

### D2 resolution: measured volume and logical WAL size

Measure the actual configured raw-WAL path, never a fixed system drive or a
fallback parent volume after path loss. kyubi-fs returns checked total/free/
caller-available bytes separately: Windows GetDiskFreeSpaceExW uses the existing
filesystem dependency; Unix uses safe `rustix::fs::statvfs` via a target-specific
direct rustix 1.1.6 dependency with fs support, already present in Cargo.lock.
This is a justified leaf dependency, avoiding new unsafe Unix FFI or a service.
Unsupported platforms, missing volumes and probe failures return explicit reasons.

Add neutral optional storage evidence to the operations-v1 cache, including path
role, sample time, byte values and structured unavailable reason. Existing decode
uses selective keys; retain version 1 with an additive optional storage member.
Missing is None, not zero. Test old/new cache readers and retain the existing
operations byte bound. No WAL persisted format or acknowledgement change.

One storage worker belongs to the existing status monitor: at most one outstanding
probe and one retained result. Reuse captured `runtime.operations_interval_ms`
and freshness policy. No repeated thread spawning on a blocked filesystem; no
join from ingestion, status capture, terminal input or quit. Retained storage
evidence carries its own timestamp and cannot inherit a fresh cache timestamp.

Expose checked logical segment-byte accounting from live WAL `Published` /
`SegmentInfo`, updated at publication, not a filesystem directory scan per sample.
Call it **WAL segment bytes**, not allocated blocks, all workspace bytes or
per-process payload bytes. Disk utilization is `(total - free) / total`;
caller-available space is separate. WAL bar is **WAL share of volume**, logical
segment bytes divided by volume total, explicitly not a WAL quota/retention cap.
`storage.segment_bytes` is a segment limit, never a whole-WAL denominator.
Zero/invalid denominator, overflow, missing/error/stale data show Unavailable.
S8 requires actual native evidence; unavailable placeholders alone cannot close it.

Backlog bars retain records and visible-window scaling, not fictitious percent
capacity; PUBACK duration is not end-to-end delivery lag. Missing write/read
traffic counters remain unavailable rather than fabricated trends. Existing
gapped/reset-aware ingress/activity trends retain actual units.

### R2 approval and verification

The user approved r2 including ADR 0035 with “makes sense continue”. The earlier
“Continue with impl” against unresolved r1 was not treated as r2 approval. The
approval record above predates implementation.

Before delivery add targeted file/F1 parity, corrupt/stale/conflicting appearance
and old-theme compatibility cases; old/new operations-cache compatibility;
actual native filesystem values at the selected path; blocked probe responsiveness;
checked WAL byte accounting across rotation/restart/failure; and actual all-tab
TUI review/help/focus/reopen walkthrough. Expand affected consumer checks to
kyubi-config/core/fs/wal/bin only where their proposed contracts change. Do not
run full-workspace/ignored tests. Diagram structure is checked; actual rendering
is not yet verified and is not claimed.

## Problem and current behavior

`kyubi open` constructs persistent controllers in
[Shell](../../crates/kyubi-tui/src/shell.rs). Current
[Theme](../../crates/kyubi-tui/src/theme.rs) has hardcoded common ANSI accents,
while [tui.toml](../../config/tui.toml) supplies domain colors to some views.
[Workspace rendering](../../crates/kyubi-tui/src/workspace_render.rs) draws
repeated framed panels. Existing dialog/review paths waste terminal space and
mix engineering detail with primary actions.

[Composition](../../crates/kyubi-bin/src/workspace_ui.rs) reads a sibling
`tui.toml`, using bundled defaults only when absent; invalid existing files error.
That file-owned theme is distinct from revisioned numeric policy. It currently
lacks the required common F1 editing workflow.
[Operations](../../crates/kyubi-core/src/operations.rs) supplies sampled links,
freshness, rates, backlog and PUBACK duration. It does not supply filesystem
capacity or total WAL bytes. Payload counters cannot substitute for either.

## ADR conformance and open decisions

| ADR | Actual constraint | Proposed application |
|---|---|---|
| [0001](../adr/0001-hexagonal-architecture.md), accepted with amendments | Core ports neutral; composition injects adapters. | UI only renders structured view data; no protocol, filesystem or SQL imports. |
| [0025](../adr/0025-operations-snapshots.md), implemented | Bounded expendable observations; missing is not zero; freshness is not liveness. | Reuse StatusRead, units and sampled phase; new capacity telemetry requires a linked amendment proposal before dependent work. |
| [0026](../adr/0026-operate-tui.md), implemented | Bounded background reader/trend, gaps/resets, ASCII/NO_COLOR; capacity sampling deferred. | Preserve these invariants. D2 explicitly revisits the deferred capacity boundary. |
| [0027](../adr/0027-unified-terminal.md), implemented | One entry point, retained controllers/drafts, independent injected ports. | Central app bar and shared visual components; no tab reconstruction or implicit saves. |
| [0028](../adr/0028-read-only-evidence-browser.md), implemented | Inspect is immutable read-only evidence with bounded asynchronous paging. | Presentation changes preserve identities, cancellation/generation guards and evidence. |
| [0033](../adr/0033-local-runtime-policy.md), implemented | Single revision authority, snapshot capture, file/F1 shared CAS; existing distinct authorities preserved. | Reuse UI numeric policy; do not silently migrate theme authority. D1 needs explicit resolution. |

### D1 — Appearance authority and file/F1 parity

Recommended direction: retain the existing workspace `tui.toml` authority and
make F1 edit/review it through a shared validated update action, using exact-file
revision checking and existing atomic-file/security infrastructure. No competing
database copy or render-time reads. Bundled defaults only for a genuinely absent
file; corrupt/unreadable files remain visible errors. A candidate update must
preserve branding/custom colors and reject stale edits. Reopen is the initial
activation boundary; clearly label it, do not pretend collector restart is needed.

The concrete owner, lease/update behavior, schema and activation are specified
in the R2 D1 resolution above and proposed ADR 0035.

### D2 — Actual storage measurements

Recommended direction: extend read-only operational evidence with optional,
timestamped storage measurements from infrastructure, through a neutral contract.
Distinguish configured WAL allocation/limit, actual WAL bytes, and filesystem
free/total bytes for the configured storage location. Separate filesystems must
not be merged into an invented denominator. Permission errors, unsupported
platforms and missing/removable volumes produce unavailable evidence with reason.

The concrete platform adapter, bounded worker, optional cache compatibility and
gauge denominators are specified in the R2 D2 resolution above and ADR 0035.

## Proposed design, ownership and flow

Extend existing Theme with semantic domain and severity styles from one captured
validated appearance snapshot. Reuse common render helpers for focus surfaces,
label/value rows, chips, action rows and content-measured modal cards. Avoid a
new widget framework. Apply helpers to all six existing workspaces, not just F2.
Configure forms and read-only Operate/Inspect provide materially different
consumers; Business/Model/Ontology get the same treatment and coverage.

```mermaid
flowchart TB
    FILE["Existing workspace tui.toml authority"] -->|"validated startup snapshot; D1 F1 update proposed"| ROOT["kyubi-bin composition"]
    STATUS["Existing StatusRead adapter; D2 storage extension proposed"] -->|"bounded observed samples"| ROOT
    PORTS["WorkspaceIo and EvidenceRead"] --> ROOT
    ROOT --> SHELL["kyubi-tui Shell: app bar and preserved controllers"]
    SHELL --> VIEW["Shared Theme, focus, cards, chips, hints and charts"]
    VIEW --> TABS["F1 Configure / F2 Operate / F3 Inspect / F4 Business / F5 Model / F6 Ontology"]
    TABS --> ACTION["Existing guarded application actions; unchanged approval semantics"]
```

Arrows show injected data/control, not new direct storage dependencies. D1/D2
are proposed extensions; existing ports/controllers are implemented. Diagram
structure checked against source; actual rendered preview not yet inspected.

### Visual and interaction rules

- S1: unfocused surfaces borderless; whitespace/dim separator; only focused
  panel has domain accent border. Modal owns focus while open.
- S2: measure wrapped content plus title/actions; center within available area.
  Overflow scrolls inside the card; fingerprints and change evidence remain
  fully accessible. Primary action and safe back use actual context labels.
- S3: terminal-native bold/emphasis; dim labels, bright values; no simulated
  variable font size or assumptions about a particular terminal font.
- S4: labelled chips, Unicode/ASCII equivalents, stable icon column and whole-row
  selection. Link state, freshness and mapping decision remain separate facts.
- S5: cyan ingress, violet egress, amber writes, green reads, pink ontology.
  Warning/error severity takes precedence over domain decoration and has text.
- S6: fill configured app-bar background; breadcrumb left; sampled phase and
  freshness right. Narrow mode shortens decoration before actionable status.
  Stale Running never becomes a live-running claim.
- S7: one contextual action-description source feeds hints and searchable help;
  supported keys remain unchanged unless explicitly designed. Esc closes help
  and restores focus/draft. Search/no-results are visible and bounded.
- S8: actual unit-labelled rate sparklines retain gaps and restart resets.
  Capacity percent requires measured numerator and valid denominator; backlog
  remains records and PUBACK remains duration, not fake utilization. Loading,
  unavailable and empty have distinct text; empty actions must exist.

## Configuration, compatibility, safety and resources

Existing appearance tokens: branding strings; RGB arrays (each channel 0–255),
logo threshold in terminal columns. Owner is presentation; source/activation as
D1. Existing UI/inspection budgets remain owned by their captured numeric policy.
R2 D1/D2 define token ranges, storage byte units and existing policy reuse;
compatibility interpretation must be tested, not hidden in Default code.
Structural cell geometry derives from terminal/content; fixture sizes are tests.

No secret material in theme/help/status. Preserve explicit trust, exact reviewed
revisions/material, separate approval and confirmation, expiry, command ownership,
independent readback and uncertain outcomes. Do not change WAL formats, mapping
authority or collector lifecycle for a visual improvement. Slow storage/help must
not block input; use existing bounded worker mechanisms. No new daemon.

## Alternatives and trade-offs

| Alternative | Decision and consequence |
|---|---|
| New TUI library | Reject initially: ratatui already supports required styling/layout; replacing it adds risk without addressing data truth. |
| F2-only visual patch | Reject: fails the all-workspace requirement. |
| Decorative percentages or payload bytes as disk usage | Reject: falsely represents evidence. |
| Copy theme into numeric DB without migration | Reject: competing authority and lost file workflow. |
| Shared helpers over existing controllers | Prefer: consistent visuals with preserved guards; requires cross-screen style/workflow coverage. |

## Implementation sequence and acceptance traceability

1. Obtain explicit approval of r2 including proposed ADR 0035 before development.
2. Approved shared appearance/focus/card/typography components: AC01–03, AC09–10.
3. Chips, palette, app bar and help across six workspaces: AC04–07, AC10–11.
4. Approved measured gauges/trends and structured states: AC08, AC10–11.
5. Native end-to-end verification and criterion-level evidence before delivery.

These are dependency steps inside the story, not permission to close S1–S8
after only the shared widgets. Material design changes return for approval.

## Verification and as-built review

Use the [story's scoped gate](../stories/2026-11-08-009-tui-visual-contract.md#smallest-sufficient-verification-gate).
Each AC maps to its numbered S component above; AC09 to D1, AC08 to D2, AC10 to
existing guarded controllers/ports, AC11 to the six-workspace state matrix.
Validate actual settings consumers, missing/invalid/stale appearance edits,
missing/error/stale telemetry, readable long evidence, keyboard and supported
mouse focus, ASCII/NO_COLOR, responsive layout and bounded/gapped trends.
Native/backend/render evidence must be labelled separately. Linux/macOS/Pi,
hardware, soak and regulatory qualification are not established by snapshots.

Implementation follows approved r2: neutral Appearance schema in core; file-owned
review/update in kyubi-config; shared Theme/presentation/help and captured tokens
in TUI; volume API in kyubi-fs; checked in-memory WAL segment accounting; optional
independently timestamped status observations via one bounded worker. No persisted
WAL format, device-write policy or collection authority changed. The bin's test-only
ratatui dependency reuses the existing library for a real-backend Shell render test.

Story evidence records verification and any delivery/qualification gaps. Diagram
structure is checked; actual Mermaid rendering is unverified. Native/Pi/macOS,
physical mouse, power-loss, regulatory and soak claims require their own evidence;
source or fixture checks do not establish those qualifications.
