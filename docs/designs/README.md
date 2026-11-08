# Story-linked technical designs

Every picked-up work item/pass needs a separate technical design before
implementation edits, including fixes, refactors, tooling, tests and documentation.
Create `YYYY-MM-DD-NNN-title.md` matching the [story](../stories/README.md), using
[TEMPLATE.md](TEMPLATE.md), and link both documents to one another. The design ID
is `DESIGN-PASS-YYYY-MM-DD-NNN`. A resumed story updates its existing design.

The story owns outcome, scope, acceptance and execution evidence. The design
explains how and why the change will work, against the ADRs, for a contributor
who has not read the chat. Link parent feature designs and existing mechanisms;
each story still needs its own current ADR/acceptance mapping. Avoid duplicating
the full parent design or creating another roadmap/tracking service.

## Before implementation

- Read actual applicable ADRs and amendments, current rules and source paths.
  Include their relative links, status and the specific constraints that apply.
- For each ADR, map the proposed design to the constraint: conforms, change needed,
  or not applicable with a reason. Explain evidence and unresolved decisions.
  A list of ADR filenames or “follows SOLID” alone is insufficient.
- Describe current behavior, proposed ownership/dependencies, reused ports and
  implementations, relevant data/control flow/contracts, alternatives/trade-offs,
  configuration/compatibility, security/resources/failure/recovery and UX effects.
- Map every story AC to the designed component/contract and its observable
  verification. Define the smallest sufficient gate; no automatic broad test run.
- Resolve ADR conflicts/gaps before dependent implementation. A new/materially
  changed architecture decision needs a linked ADR proposal with rationale and
  supersession/amendment relationship, following repo conventions. Do not silently
  rewrite an accepted ADR or treat a design as an ADR replacement. Do not invent
  an ADR for a routine conforming fix; record the reason none is needed.
- Current explicit user requirements take precedence over older guidance. Record
  the discrepancy and its ADR treatment; pause for a genuinely required decision,
  not for routine implementation choices within existing authorization.
- Mark the design Ready for discussion after conformance/open-decision review.
  Present the revision, diagram, scope, alternatives, ADR fit, risks and strict
  acceptance to the user; mark story/design Awaiting approval. Follow the
  [approval gate](../../rules.md#technical-design-discussion-and-approval-gate).
- Development starts only after explicit approval of that presented revision/scope.
  Record approver/date/message/reference and approved revision/scope in both
  records; no automatic approval from Ready, blanket access, silence or a generic
  roadmap continue. Material design/scope/ADR/safety/acceptance changes require
  renewed discussion/approval; routine steps within approved scope do not.
- This is a mandatory approval/review gate, not automated enforcement.

## Keep the design useful

Every technical design must include a subject-specific explanatory diagram before
Ready, including a documentation-only design. Follow the mandatory
[diagram contract](../../rules.md#technical-documentation-diagram-contract): label
components/concepts, relationships/flow, ownership and implemented/planned state.
Diagrams cannot be N/A; unrelated sections may be N/A with a concrete reason.
Keep the diagram consistent with the as-built design and record actual syntax/
structure/render verification. Never substitute a generic template example for
the subject's actual design, or hide a required missing operator workflow.

```mermaid
flowchart LR
    STORY["Story: outcome and strict acceptance"] --> DESIGN["Separate ADR-aligned technical design"]
    ADR["Applicable ADR constraints"] --> DESIGN
    DESIGN --> DIAGRAM["Subject-specific components and relationship diagram"]
    DIAGRAM --> READY["Present revision for discussion"]
    READY --> APPROVAL["Explicit user approval recorded"]
    APPROVAL --> BUILT["Implementation and as-built diagram update"]
```

The diagram shows document responsibilities and readiness, not runtime components.

Update the design and affected ADR/AC mappings before implementing a material
design change. Preserve the reason and before/after decision record. At closure,
record the as-built result, deviations, final ADR conformance and exact evidence
links/qualification limits; keep test execution detail in the story rather than
copying logs. A design is not proof the feature works.

New work follows this gate. Existing unfinished work documents its actual current
design before further implementation; completed historical passes are not
retroactively labelled as having had a design/review they did not have.
