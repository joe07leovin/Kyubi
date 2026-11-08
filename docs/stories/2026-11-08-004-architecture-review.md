# PASS-2026-11-08-004 — Current architecture and ADR navigation

Status: Verified; delivery is the containing commit after confirmed private push

## Story, design and scope

As a contributor reading the root README or an ADR, I need current architecture,
source-backed implementation boundaries and an index of all ADRs, so historical
plans are not mistaken for shipped behavior.

User request: check all ADRs and README for stale guidance and add architecture
diagrams. Design: [separate technical design](../designs/2026-11-08-004-architecture-review.md).
Parents: [rules](../../rules.md), [delivery roadmap](../delivery-roadmap.md),
[configuration audit](../configuration-audit.md), [integration roadmap](../integration-roadmap.md).
Their full runtime/configuration/plug-and-play contracts remain open where tracked;
this documentation audit does not qualify or implement them.

Baseline: main cfb275a37354de8988256c9120995378cfab6348; verified private
ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve settings.rs and
untracked tools/local-demo.ps1. Read rules, instructions, checklist, Windows guide
and ADR records before documenting their interpretation.

In scope: root README, ADR index/current interpretation, targeted historical
cross-references/corrections where needed, this story/design. No runtime edits,
renames, new architectural decisions, release qualification or broader refactor.
Ownership: contributor documentation; source/code and existing ADR amendments are
evidence. Protocol/vendor/platform variation stays behind existing ports/adapters.
Reuse existing roadmap and instruction links; no duplicate implementation backlog.
No settings, stored formats, credentials, WAL, operator UI or running services change.

## Strict acceptance and verification

| ID | Observable outcome | Required check | Result |
|---|---|---|---|
| AC01 | All 33 existing numbered ADRs have a navigable review entry with current scope, amendment relationships and source evidence/remaining limits. | Inventory matches files; read decisions/amendments and inspect corresponding code. | VERIFIED |
| AC02 | Root README explains Kyubi/Kokonoe/Nexo and shows data/control boundaries in an architecture diagram. | Mermaid source review against composition and ports; planned components visibly distinguished. | VERIFIED |
| AC03 | Stale commands, naming and implementation claims have actionable current pointers; historical decision/format bytes remain intact. | README and targeted ADR diff review, evidence links. | VERIFIED |
| AC04 | Native versus external adapter support, business actions, configuration and cloud/analytics limits are stated accurately. | Source/roadmap cross-check; no unsupported completion, compliance or platform claim. | VERIFIED |
| AC05 | Contributor can follow README to ADR index, workflow and relevant implementation without broken local links. | UTF-8, whitespace, local links, 33-row coverage, diagram structure, staged scope. | VERIFIED |

Gate: documentation/source inspection only; no Cargo, Docker, ignored or workspace
runs. No runtime behavior changes. Diagram syntax/structure checked locally;
actual GitHub rendering not qualified unless observed.

## Execution and closure

AC01: inventoried all 33 numbered records; reviewed decisions/amendments/as-built
sections and corresponding code paths. docs/adr/README.md records one current
interpretation and source reference per ADR. Each ADR now links that guide with
its specific current-scope note. AC02: README includes data/ownership and isolated
command/readback Mermaid diagrams, visibly marking planned Nexo/validation.
AC03: corrected removed operate guidance, historical naming/status interpretation,
two composition roots and stale stop-for-approval wording in 0020. Original ADR
bodies/format identifiers preserved except that explicit workflow correction;
verified by comparison with HEAD before final formatting of inserted notes.
AC04: inspected architecture.rs, core ports/record/log vocabularies, native setup
registry, business_preview/run_business, outbox/plugin/traversal, settings adapter,
command coordinators, TUI shell and Parquet path. API/check crates are placeholder
files, not shipped servers/engines. README/index explicitly retain unfinished
configuration/installed-plugin/native business/CMMS/cloud/analytics qualification.
AC05: all concrete local file links across 37 scoped documents resolve, 33-record
inventory matches index, reciprocal story/design links and five AC mappings checked.
UTF-8 and new-line whitespace/diagram structure/staged scope checked before commit.
No runtime tests run or live state changed. GitHub graphical rendering unverified.
An initial Python output attempt hit Windows cp1252 console encoding; reran with
explicit UTF-8 output. No source or evidence was changed by that read failure.

| Rules gate | Result / evidence |
|---|---|
| Scope and ownership | PASS: verified private main; 37 docs only, settings.rs/local-demo.ps1 excluded. |
| Agnosticism and coupling | PASS: diagrams preserve inward ports, shared infrastructure and separate write root; existing composition debt named, not certified away. |
| Configuration | N/A to runtime changes: no tunable/schema/authority changes; current file/F1 and remaining acceptance stated accurately. |
| Adapter extensibility | N/A to implementation: no host changes; registered native OPC UA versus uncompleted installed-package workflow explicitly distinguished. |
| Reuse | PASS: existing ADR/roadmap/source references; no service, store, dependency or new delivery backlog. |
| Operator outcome and TUI | PASS for contributor navigation: README -> diagrams/index -> record/source/setup links. Runtime screen checks N/A; no UI changes. |
| Safety and compatibility | PASS: immutable bytes/record labels retained; read/write WAL ownership and independent readback shown. No data or running services changed. |
| Security and resource bounds | PASS: scoped local source inspection; no credentials published or storage operations; limits and security qualification not overstated. Runtime tests N/A. |
| Verification | PASS: local docs/source checks; no Cargo/Docker/full-workspace/ignored tests. GitHub rendering and runtime/hardware/security qualification not claimed. |
| Documentation and delivery | PASS for review; containing commit/private push checked at closure. No tag/release qualification warranted. |

Remaining parent roadmap unchanged. This review reconciles documentation; it does
not implement API/check engines, finish configuration or certify all architecture.
No background job belongs to this pass.
