# PASS-2026-11-08-005 — Context product scope and mandatory technical diagrams

Status: Verified; delivery is the containing commit after confirmed private push

## Outcome and contract

User: update README with committed two-way execution, model-based context help,
document context and business feedback; every technical document must have a
diagram explaining what is what. Entry: README and contributor design/doc workflow.
Design: [DESIGN-PASS-2026-11-08-005](../designs/2026-11-08-005-context-and-diagrams.md).
Parents: [rules](../../rules.md), [delivery roadmap](../delivery-roadmap.md),
[business/document context](../business-relationships-and-documents.md).
Full parent runtime, configuration and plug-and-play acceptance remains unchanged;
this documentation pass does not implement those features.

Baseline: private main 6212ade070ad4f7bcf8c482e7b0e5c254628891f; origin
ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve settings.rs and
untracked tools/local-demo.ps1. Read rules, AGENTS/CLAUDE, checklist, templates,
Windows guide, ADR 0017/0030 and business relationship requirements.

In scope: README, rules, AGENTS, playbook, checklist, design guide/template and
this story/design. No runtime, new ADR decision, dependency, service, ML algorithm,
release claim or wholesale historical-document rewrite. Existing missing diagrams
remain an explicit coverage gap, not waived or claimed fixed by a policy change.
Ownership: product/contributor docs. Reuse current context and command contracts;
all protocol/vendor/platform differences remain adapter-owned. No settings/data/
WAL/UI/credentials/resource or supported-caller changes.

## Acceptance

| ID | Observable outcome | Check | Result |
|---|---|---|---|
| AC01 | README commits two-way execution and context enrichment to product scope while distinguishing delivery state and deployment write activation. | Explicit required scope and current capability table remain consistent. | VERIFIED |
| AC02 | Reader can distinguish model, ontology, observations, manuals, business feedback, suggestions and approved context in a labelled target diagram. | Graph plus provenance/time/access/conflict/review explanation; links existing requirements. | VERIFIED |
| AC03 | All contributors are required to put explanatory diagrams in every technical document; technical designs cannot waive them as N/A. | Rules, agent/playbook/checklist and design guide/template agree. | VERIFIED |
| AC04 | Diagrams name actual components/ownership and relationships, label planned state, stay current and are reviewed; policy does not claim automation or all older docs compliant. | Diagram quality/verification rule and explicit legacy coverage gap. | VERIFIED |
| AC05 | Changed docs, reciprocal story/design links and AC mappings validate with exact scoped private delivery. | Links/UTF-8/new-line whitespace, diagram structure, diff/staged scope. | VERIFIED |

## Documentation flow

```mermaid
flowchart LR
    U["Product requirements"] --> R["README scope and context diagram"]
    U --> G["Mandatory diagram rule"]
    G --> D["Design template / contributor checklist"]
    D --> V["Actual diagram and acceptance review"]
```

Gate: docs/source comparison and local checks only. No Cargo/Docker/runtime gate;
GitHub graphical rendering not qualified. Existing missing technical diagrams must
be tracked honestly, and cannot be treated as newly verified or exempt.

## Closure

AC01: README introduction and architecture distinguish required two-way/context
product scope from incomplete workflows and explicit deployment write activation.
AC02: new target graph connects observations/model/ontology/documents/feedback,
context help, human review, policy/approval/execution and independent readback;
nearby prose preserves provenance, revisions, time validity, access and conflict.
AC03: rules diagram contract, AGENTS, playbook, checklist and design guide/template
require explanatory diagrams; removed the earlier optional/N/A design exception.
AC04: ownership, implemented/planned state, consistency and actual rendering evidence
are required. Rules explicitly acknowledge existing omissions, no CI/client
compliance guarantee, and do not reinterpret old reviews as diagram-qualified.
AC05: nine scoped files passed UTF-8/whitespace, 105 concrete local file/anchor
links, eight Mermaid structure checks and strict product/gate text assertions.
Initial link check incorrectly treated the existing template YYYY-MM-DD story
placeholder as a concrete file; corrected the checker to exclude only explicit
template placeholders, then checks passed. No product link was waived.
Final diff/staged scope reviewed; runtime code/data and user files untouched.

Existing coverage is unfinished: prior designs 002, 003 and 004 lack diagrams.
Other older technical docs also require subject-specific backfill under the same
rule; this is not an assertion of repository-wide diagram compliance. Their
historical bodies/reviews were not rewritten in this bounded policy/product pass.
GitHub graphical rendering remains unverified; structure checks are not rendering.

| Rules gate | Result / evidence |
|---|---|
| Scope and ownership | PASS: private main/origin checked; nine docs only; settings.rs/local-demo.ps1 excluded. |
| Agnosticism and coupling | PASS: product/context diagram is vendor-neutral; no runtime boundaries changed. |
| Configuration | N/A: no settings/defaults/authority/consumer changed. |
| Adapter extensibility | N/A: no adapter host/setup changes; existing acceptance and current limits retained. |
| Reuse | PASS: existing context/command/ADR and contributor workflow reused; no new services or trackers. |
| Operator outcome and TUI | PASS for documentation entry: README provides context diagram/explanation and workflow links. Runtime screens N/A. |
| Safety and compatibility | PASS: separate approval/readback and evidence provenance retained; no data/format changes. |
| Security and resource bounds | PASS: no external disclosure, runtime/storage or credential changes; context access/review limits stated. |
| Verification | PASS: local document/link/structure/scope checks; Cargo/Docker/platform/hardware N/A. Rendering and old-document coverage explicitly unverified/unfinished. |
| Documentation and delivery | PASS for scoped docs; containing commit and verified private push establish delivery. No tag warranted. |

Product implementation and broader documentation backfill remain distinct from
this completed README/instruction update. No running background job belongs to
this pass.
