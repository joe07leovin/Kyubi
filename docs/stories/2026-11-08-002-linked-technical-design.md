# PASS-2026-11-08-002 — Link each story to an ADR-aligned technical design

Status: Verified; delivery is the containing commit after confirmed private push

## Story and parent acceptance

As a new contributor, I need a separate technical design linked from each story
and mapped to applicable ADRs before implementation, so I can understand the
intended change, constraints and verification without reconstructing chat history.

User request: require this for every picked-up work item. Parent:
[rules.md](../../rules.md), [pass workflow](README.md).
Technical design: [DESIGN-PASS-2026-11-08-002](../designs/2026-11-08-002-linked-technical-design.md).
Applicable architecture reference: [ADR 0001](../adr/0001-hexagonal-architecture.md).
This adds a design gate; it does not weaken full configuration/adapter acceptance.

## Baseline and scope

Before edits: private main c870abe8b9d7c9f3d3e96585536be44d82fad4b7,
origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve settings.rs
residue and tools/local-demo.ps1. Read rules, AGENTS, checklist, story workflow/
template, Windows guide and ADR 0001.

In scope: documentation workflow entry points, story template, dedicated designs
folder/template, this story and its separate example design. Out of scope:
runtime/code/configuration changes, ADR policy changes, CI automation and
retroactively claiming designs existed for completed passes.

## Acceptance criteria fixed before implementation

| ID | Given / when / then | Check and evidence | Result |
|---|---|---|---|
| AC01 | Every new story links a separate technical design and that design links back, before implementation. | Entry points, templates and this example pair. | VERIFIED |
| AC02 | Design identifies applicable ADRs with decision/constraint, application, conformance/change and evidence. | Explicit ADR matrix; not just a list of filenames. | VERIFIED |
| AC03 | New contributors can locate current behavior, proposed design, ownership, contracts/data flow, alternatives, safety/configuration/UX and verification. | Required template sections with concise valid N/A for unaffected areas. | VERIFIED |
| AC04 | ADR conflicts/gaps and material architecture changes are resolved/documented before dependent implementation; user requirements are not silently waived by historical ADRs. | Workflow change-control and ADR decision rule. | VERIFIED |
| AC05 | Design maps story criteria to implementation and verification; final as-built differences and qualification limits stay visible. | AC traceability and as-built sections. | VERIFIED |
| AC06 | Ready requires story plus design readiness; existing authorization does not acquire another routine approval loop. | Story/checklist/rules/AGENTS agreement. | VERIFIED |
| AC07 | This documentation-only pass changes no runtime behavior, preserves user work and validates links, section/AC coverage and whitespace before private delivery. | Scoped document gate and staged-file check. | VERIFIED |

## Ownership, risk and verification scope

Repository-level contributor documentation, independent of protocol/language/OS.
Reuse rules, stories and existing ADRs. Risks: ceremonial duplicated documents,
conflicting authorities, stale design, scope creep and unsupported automation
claims. The separate design carries technical detail; the story keeps outcome,
acceptance and execution evidence. Neither is another milestone backlog.

Gate: document/link/template/ADR-matrix/AC traceability and Git whitespace/scope
checks. Runtime fmt/Clippy/tests, Docker, UI/hardware and WAL qualification are
N/A: no executable code, settings, data formats or operator behavior change.

## Execution and closure

Story and separate design were recorded before the workflow implementation edits.
The design was checked against ADR 0001 and the current user requirement; no new
runtime architecture decision or ADR was needed. Nine-file document checks passed:
concrete local links (template placeholders excluded), required design headings,
mutual story/design links, seven criterion mappings and UTF-8/whitespace. Reviewed
all instruction entry points for design-before-implementation and Ready semantics.

| rules.md gate | Result / evidence |
|---|---|
| Scope/ownership | PASS: verified private main/base; nine workflow documents only; user files preserved. |
| Agnosticism/coupling | PASS: contributor workflow is protocol/language/OS neutral; ADR mapping preserves inward boundaries. |
| Configuration | NOT APPLICABLE to runtime: no settings/authority/default changes; full contracts retained. |
| Adapter extensibility | NOT APPLICABLE: no adapter implementation or host feature claimed. |
| Reuse | PASS: existing story/checklist/ADR workflow extended; no new tracker/service or duplicated runtime. |
| Operator/TUI | NOT APPLICABLE to runtime: only contributor documents and navigation change. |
| Safety/compatibility | PASS: no WAL/data/API changes; no retroactive design claims for completed passes. |
| Security/resources | PASS: no credentials, runtime processes or resource-policy changes. |
| Verification | PASS: document structure, links, reciprocal references, criterion coverage and whitespace/scope checks. |
| Documentation/delivery | PASS for document consistency; actual delivery is the containing commit/private push verified at closure. |

All AC01–AC07 are verified for the stated documentation outcome. No Cargo/Docker
or runtime tests were needed or run. Parent implementation/qualification work is
not marked complete by this pass. The containing commit/private-origin reachability
and final report supply delivery evidence without a self-referential extra commit.
