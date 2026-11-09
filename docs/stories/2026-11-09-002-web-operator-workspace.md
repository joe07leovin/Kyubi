# PASS-2026-11-09-002 — Kyubi web operator workspace

Status: Awaiting approval. Design r1; documentation prepared, implementation not started.

## Story, scope and approval

As an operator, I need one understandable application for connections, collection,
operations, evidence, business actions and context without programming pipelines.

Design: [web architecture r1](../designs/2026-11-09-002-web-operator-workspace.md).
Decision proposal: [ADR 0036](../adr/0036-web-primary-operator-interface.md).
Parents: [delivery roadmap](../delivery-roadmap.md), [configuration audit](../configuration-audit.md),
[integration roadmap](../integration-roadmap.md), [CMMS roadmap](../cmms-roadmap.md),
and the complete [rules](../../rules.md), especially configuration and installed
plug-and-play acceptance. This story does not shrink or close those contracts.
The [earlier prototype](2026-11-09-001-operator-ux-groundwork.md) is historical
groundwork, not the implementation template: it omitted the complete shell and
used only sample tags. No additional prototype is requested.

Baseline verified: main, 90cb2d815c126af80d3a8e64a4ab6f91aab4890d,
private origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git.
Preserve the existing settings.rs edit, user tools/local-demo.ps1, all runtime
state, credentials and WALs. Scope now is stories/design/ADR for review only.
The user's request authorizes preparing these documents, not developing r1.
Approval record: none; present this revision in chat and await explicit approval.
Material architecture, safety, scope or acceptance changes require renewed review.

## Child stories and implementation dependency order

| Child | Workspace / useful outcome | Separate technical design |
|---|---|---|
| [003 — Connection setup](2026-11-09-003-connection-setup.md) | Capability-driven setup within Configure | [Design](../designs/2026-11-09-003-connection-setup.md) |
| [004 — Configure](2026-11-09-004-tag-catalogue-and-configuration.md) | Large tag catalogue, TQL, mapping, reviewed activation | [Design](../designs/2026-11-09-004-tag-catalogue-and-configuration.md) |
| [005 — Operate](2026-11-09-005-runtime-operations.md) | Truthful connection, polling, delivery and storage status | [Design](../designs/2026-11-09-005-runtime-operations.md) |
| [006 — Inspect](2026-11-09-006-evidence-explorer.md) | Bounded evidence search and linked audit history | [Design](../designs/2026-11-09-006-evidence-explorer.md) |
| [007 — Business](2026-11-09-007-business-resources-and-actions.md) | Source-grouped business resources and governed actions | [Design](../designs/2026-11-09-007-business-resources-and-actions.md) |
| [008 — Model](2026-11-09-008-context-model.md) | Approved company schemas and mapping requirements | [Design](../designs/2026-11-09-008-context-model.md) |
| [009 — Ontology](2026-11-09-009-ontology-and-knowledge.md) | Reviewed meaning, relationships and documentary context | [Design](../designs/2026-11-09-009-ontology-and-knowledge.md) |

The common shell/theme/security is owned here, not duplicated in seven children.
Build that foundation first. Configure depends on setup and the Model's approved
schema contract; deliver that narrow Model capability before declaring Configure
complete. Business actions depend on real command transport/readback qualification,
not just Inspect navigation. Children remain individually unimplemented/unapproved.

```mermaid
flowchart TD
    ROOT["002 Shared web shell, theme, security"] --> SETUP["003 Connection setup inside Configure"]
    ROOT --> MODEL["008 Model: approved schema contract first"]
    SETUP --> CONFIG["004 Configure: catalogue, TQL, mapping, activation"]
    MODEL --> CONFIG
    CONFIG --> OPERATE["005 Operate: measured status"]
    OPERATE --> INSPECT["006 Inspect: original evidence"]
    INSPECT --> BUSINESS["007 Business: resources and governed actions"]
    MODEL --> ONTOLOGY["009 Ontology: meaning and evidence links"]
```

These are implementation dependencies, not a runtime pipeline canvas. Full Model
and Ontology editing can follow the narrow schema dependency. Diagram structure
review is required; rendered verification will be recorded separately.

## Ownership, reuse, safety and variation

React/TypeScript owns presentation and local edit state; Rust owns authority,
queries, adapters, budgets, credentials, policy, WAL and command coordination.
Reuse WorkspaceIo/StatusRead/EvidenceRead via explicit application services; do not
expose terminal controllers or create a second WAL writer. Transport and file I/O
stay outside domain. Current ports may need bounded service extensions; source
presence is not proof that every proposed operation exists.
Adapter-declared identities, settings, resources and actions drive shared screens;
no protocol/vendor/language name switches. Rust-native and external-process adapter
claims retain the full installation/lifecycle proofs in rules.md. OS, storage and
cloud do not change model identities or require platform paths in React.

The web adds no write permission. Reuse separate gateway, requester/approver,
expiry, ownership, durable intent and independent readback. Keep uncertainty and
failed activation visible. No automatic trust, command retries or raw JSON forms.
Local web security must precede mutation endpoints; no secrets in client assets,
URLs, browser storage, analytics or logs. Remote Nexo access remains separate.

## Parent acceptance fixed for every child

| ID | Observable requirement | Required evidence; current result |
|---|---|---|
| WEB01 | One installation serves bundled React/TypeScript locally; users install no Node service. Existing CLI/TUI/data remain usable until explicit migration. | Packaged clean-machine launch and preserved-state check; UNIMPLEMENTED. |
| WEB02 | Configure, Operate, Inspect, Business, Model, Ontology persist across navigation, with recoverable drafts, visible actions and documented keyboard shortcuts. | Actual six-workspace browser workflow; UNIMPLEMENTED. |
| WEB03 | Bauhaus order + Material interaction: purposeful geometry, hierarchy, readable labels, consistent focus, typography and spacing; no hero, decorative dashboard, gradient tiles or pipeline canvas. | Review real populated/empty/error screens; UNIMPLEMENTED. |
| WEB04 | Central theme alone owns concrete styling defaults. Components reference semantic tokens; no inline style attributes/React style props/JS style mutations, local magic styling or library-injected style bypass. | Source/dependency checks plus runtime DOM checks, non-default theme and reopen; UNIMPLEMENTED. |
| WEB05 | Text search and optional Rust-owned TQL use indexed bounded catalogue queries; increasing catalogue cardinality, source count, long names, hidden selections and bulk edit remain usable without loading the entire catalogue/WAL or rendering every row. Current observed tag count is neither a limit nor a scalability guarantee. | Workload matrix varying cardinality, source count, update rate and payload size, actual backend workflow and measured resource bounds; UNIMPLEMENTED. |
| WEB06 | Company-approved schemas drive mapping; standards are explicit choices. Original evidence survives versioned reviewed derivations. | Import/review/map/CAS/reopen with non-ISA schema; UNIMPLEMENTED. |
| WEB07 | Source/resource/operation capabilities determine setup, polling and actions for PLC and business systems; unsupported paths are explicit. | Native plus independent/external adapter proofs appropriate to claim; UNIMPLEMENTED. |
| WEB08 | Loading, empty, partial, invalid, stale, disconnected, cancelled and error states preserve work and explain the next safe action; status never invents measurements or liveness. | Scoped interaction/backend evidence per child; UNIMPLEMENTED. |
| WEB09 | Actions preserve audit, separate approval, exact revision, expiry, duplicates, ownership and independent confirmation. | Disposable success/failure/uncertainty/restart and readback; UNIMPLEMENTED. |
| WEB10 | Safe local transport, bounded queries/jobs/cache, no secrets in assets; UI cannot bypass backend authorization. | Origin/Host/auth/CSRF/resource tests at service boundary; UNIMPLEMENTED. |
| WEB11 | Async reads avoid unnecessary waterfalls; route bundles split; caches deduplicate; stale responses cannot replace new intent; high event rates do not cause per-event UI renders or unbounded queues; no speculative memoization or command retry. | Focused varied-rate traces/build report, overload/recovery and stale-request regression; UNIMPLEMENTED. |
| WEB12 | Accessible labels, contrast, focus, keyboard, zoom and touch; typography size/weight/line-height/letter spacing all token-owned. Dense data is readable, not shrunk to fit. | Affected-workflow accessibility and viewport checks; UNIMPLEMENTED. |

## Smallest gate, configuration and closure

Documentation pass: link/backlink/coverage, diagram structure, proposal status,
whitespace and staged-scope checks only. No Cargo, Docker, install or prototype run.
Each child specifies its own focused code/flow gate; do not run whole suites by
default. Runtime tunables need declared owner/unit/range/default/activation and
same validated file and UI action; the central theme may contain static defaults.
Changing presentation authority requires explicit migration, not overwriting tui.toml.

Rules gates for this preparation: ownership/variation/reuse/safety PASS by unchanged
runtime boundary; implementation configuration/extensibility/runtime tests N/A
for documentation only; implementation and user visual acceptance remain pending.
No child is Done and no parent capability is claimed delivered by these documents.

## Preparation evidence and handoff

2026-11-09: user clarified not to fixate on an observed tag count. Before delivery,
updated WEB05/WEB11, CFG01 and shared architecture to vary cardinality, source count,
event/poll rates and payload size independently; bounded display does not permit
dropping durable observations. This is part of r1 presented for review, not an
implementation scope expansion.

Documentation checks passed: 17 new story/design/ADR documents have explanatory
Mermaid blocks with balanced fences, valid local links, explicit pending approval,
no replacement characters or trailing whitespace; all seven child pairs link both
ways. git diff --check passed. Diagrams were reviewed structurally against source
boundaries; rendered Mermaid previews were not inspected. Those checks establish
document structure, not accepted UX, browser security or executable enforcement.

Only rules/playbook navigation, roadmap/ADR reading guide and this review package
are changed. No prototype, dependencies, services, Cargo/Docker tests, trust changes
or device writes. Pre-existing settings.rs/local-demo.ps1 remain excluded.
Story/designs remain Awaiting approval; runtime ACs remain UNIMPLEMENTED/Pending.
The containing documentation commit/private push identifies this preparation;
no implementation milestone tag. Next action is discussion of r1 and its named
preimplementation security/contract/dependency decisions, not automatic coding.
