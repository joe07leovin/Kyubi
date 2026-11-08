# PASS-2026-11-08-006 — Explicit technical-design discussion and approval gate

Status: Verified instruction transcription; no roadmap design approval recorded

## Request and scope

User instruction: completed technical designs must be presented for discussion;
development starts only after approval; record this in rules. This exact policy
update is explicitly requested. It is not approval of a roadmap implementation or
an assertion that an unpresented design was approved. No runtime work has started.
Design: [DESIGN-PASS-2026-11-08-006](../designs/2026-11-08-006-design-approval.md).
Parents: [rules](../../rules.md), [design workflow](../designs/README.md).

Baseline: private main 86920d1b5f2076700a346378b1a85bfa0ef79d79, origin
ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve settings.rs and
untracked tools/local-demo.ps1. Only prior read-only roadmap inspection ran;
no background build or implementation needs stopping.

Scope: mechanically record the user's precise approval instruction consistently
in rules, AGENTS, playbook, checklist, story/design guides/templates and root README.
No code, new runtime ADR, configuration, service, data, credentials or deployment
changes. Historical pass records are not retroactively rewritten. Existing full
configuration/plug-and-play/diagram/testing acceptance remains unchanged.

## Acceptance

| ID | Required outcome | Evidence | Result |
|---|---|---|---|
| AC01 | Technical design is presented with scope, diagram, ADR fit, risks, alternatives and acceptance before implementation. | Rules, playbook and design guide/template agree. | VERIFIED |
| AC02 | Explicit approval records approver, design revision, date/message and scope; Ready or generic continue is not approval. | Approval record in both templates; lifecycle distinguishes discussion from approved. | VERIFIED |
| AC03 | Material design/scope/ADR/safety/AC changes return to discussion; work within approved design avoids repetitive step approvals. | Consistent continuation and change rules. | VERIFIED |
| AC04 | Legacy proceed-without-design-approval instructions are reconciled; no fictional automation, review or approval claim. | Active instruction scan and historical-record preservation. | VERIFIED |
| AC05 | Documentation changes pass local links, diagrams, UTF-8/whitespace and exact scope checks; roadmap code remains untouched. | Docs gate and scoped delivery. | VERIFIED |

```mermaid
flowchart LR
    USER["User requests explicit approval policy"] --> DOCS["Record exact instruction in contributor docs"]
    DOCS --> NEXT["Next roadmap design: present for discussion"]
    NEXT --> WAIT["Await explicit design approval"]
    WAIT --> DEV["Development within approved scope"]
```

Docs-only gate: no Cargo/Docker/runtime tests. Record actual diagrams/links and
approval limits; no graphical rendering claim. All ten rules gates at closure.

## Closure

AC01: canonical rules gate and playbook/design guide require presentation of
revision, diagram, alternatives, ADR fit, risks, scope and acceptance. AC02:
Awaiting approval/Approved states and explicit approver/date/message/revision/scope
fields added to both templates; no approval inferred from Ready or prior access.
AC03: material-change reapproval and within-design continuity explicitly aligned.
AC04: contradictory active automatic-Ready/no-new-approval wording replaced in
nine instruction/entry documents; historical stories/ADRs unchanged. No approval
was fabricated; this is transcription of the user's exact policy instruction.
AC05: 11 scoped documents passed UTF-8/whitespace, 114 concrete file/anchor links,
10 Mermaid structure checks and active-guidance/approval-field assertions.
Template YYYY-MM-DD placeholders excluded explicitly, not treated as real links.
Actual graphical rendering unverified. No Cargo, Docker, code or live-state changes.

| Rules gate | Result / evidence |
|---|---|
| Scope and ownership | PASS: verified private main; 11 documentation files; user settings.rs/local-demo.ps1 excluded. |
| Agnosticism and coupling | PASS: contributor workflow only; no domain/protocol/infrastructure change. |
| Configuration | N/A: no tunable, schema, store authority or consumer changed. |
| Adapter extensibility | N/A: no host/setup/runtime change; full existing contract retained. |
| Reuse | PASS: existing rules/playbook/story/design/checklist entry points reused; no new framework/tracker. |
| Operator outcome and TUI | PASS for contributor documentation workflow; runtime UI N/A. |
| Safety and compatibility | PASS: no WAL/data/command authorization changes; historical records preserved. |
| Security and resource bounds | PASS: local docs only, no credential/external disclosure/runtime resource changes. |
| Verification | PASS: 11-file document/diagram/links/consistency checks; runtime/platform tests N/A. |
| Documentation and delivery | PASS for exact user-directed policy recording; approval records added for future designs, not invented. Scoped commit/private push verified at closure; no tag warranted. |

The next roadmap technical design must be presented and approved before
development. Only story/design preparation and read-only investigation may proceed
until then. No running background job belongs to this pass.
