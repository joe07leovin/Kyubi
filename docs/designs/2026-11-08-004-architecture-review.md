# DESIGN-PASS-2026-11-08-004 — Source-backed architecture documentation

Status: As-built verified; delivery evidence in linked story

Story: [PASS-2026-11-08-004](../stories/2026-11-08-004-architecture-review.md).
Author self-review, 2026-11-08, private main cfb275a; no independent review claimed.

## Evidence and ADR conformance

README lacks a diagram and describes transitional business/runtime composition.
Several early ADRs retain Proposed headers despite later implementation sections;
0006/0014/0018 use historic publisher names, 0026 describes a removed standalone
command, and 0001's original dependency rule has later exceptions. Preserve the
historical decisions and format identifiers; add current navigation/clarification.

| ADR family | Constraint / application | Evidence approach |
|---|---|---|
| 0001/0011/0022/0031 | Neutral core, application ports, isolated write adapters, shared security infrastructure; later exceptions refine original crate rule. | Read architecture dependency test and Cargo composition; link exact code. |
| 0002–0004/0015/0021 | Canonical bytes, sealing/import ownership, recoverable evidence and platform-specific durability. | Check record/WAL modules; do not rename immutable identifiers or imply cloud transport exists. |
| 0005–0010/0013–0020 | Adapter and publisher/mapping designs include both shipped and proposed slices. | Review every record's decisions/amendments, sources and current qualification notes; index separates scope from historical status. |
| 0023–0030/0032–0033 | Activation differs from storage; snapshots differ from audit; business runtime/action and settings migration limits remain explicit. | Follow CLI/TUI composition, config and business modules plus current roadmap. |

No new ADR needed: documentation reconciles existing decisions and newer standing
requirements, without choosing a new architecture or declaring acceptance complete.
Any discrepancy beyond documentary correction is recorded as a qualification gap,
not silently implemented or retroactively approved.

## Design, alternatives and ownership

Create docs/adr/README.md as a 33-record navigation/reconciliation table, not another
backlog. Each row links the ADR and representative code, names refinements and
implementation limits. Root README has readable Mermaid runtime/data flow and
links to index; source dependencies and control boundaries are explained nearby.
Target only demonstrably stale text/current pointers; retain historical bodies.
Do not mark all proposals Accepted merely because supporting code exists. Avoid
rewriting whole ADRs, blanket status promotion, copied roadmaps and speculative
services. Native business/external process distinctions remain explicit.

Diagram uses portable Mermaid flowchart syntax, named nodes, no renderer-specific
plugin or new dependency. Planned Nexo/analytics must be visually/textually distinct;
a command transport must not imply that the publisher grants device-write authority.

## Acceptance mapping / sequence

| AC | Artifact and check |
|---|---|
| AC01 | All-record ADR index and source-backed review. |
| AC02 | Root README data/control diagram and ownership prose. |
| AC03 | Current pointers/corrections while preserving decision history and bytes. |
| AC04 | Source-checked capability/status wording and outstanding qualifications. |
| AC05 | Local link/inventory/diagram/encoding/whitespace and exact staged scope checks. |

Sequence: story/design first; inspect ADR decisions/amendments and code; write
index and README/cross-references; validate; record as-built; commit/private push.

## Safety, UX and verification

No settings, migration, API, WAL, credential, runtime, UI or resource-budget change.
Contributor navigation is the normal workflow under test. No Cargo/Docker or UI
rehearsal required. Review links and diagram structure plus code-backed statements;
GitHub graphical rendering, runtime/hardware/soak/compliance not qualified here.
Existing user edits remain unstaged. All ten rules gates recorded in story.

## As-built review

Updated root README, added ADR reading guide, and added specific current-reading
notes to all 33 numbered ADRs. Corrected the obsolete stop-after-step instruction
in 0020. No architecture decision/status was promoted or immutable format changed.
Scope is 37 Markdown files including story/design. Actual code constraints and
remaining ownership/workflow gaps are documented; no runtime refactor performed.
Five story ACs map to the planned artifacts. Local file links, complete inventory,
UTF-8, new-line whitespace and Mermaid structure reviewed. Actual GitHub rendered
appearance remains unverified; no runtime/platform/security/hardware gates claimed.
No material design deviation or new ADR required. Author self-review only.
