# Repository instructions

**Every developer and agent must read [rules.md](rules.md) before starting each
development pass, before planning or editing.** Follow its mandatory before,
during and pre-commit gates; reading it once in an earlier session is insufficient.

It records the user's standing architecture, UX, safety, verification and
delivery requirements. Also read applicable deeper instructions and relevant
ADRs; preserve the user's current task scope and existing work.

A failed required gate blocks a completion claim. Protocol/vendor behavior stays
in adapters; reusable mechanisms stay shared; composition only wires them.

**Hard requirements:** follow the Configuration and Plug-and-play acceptance
contracts in rules.md. Before editing, record the user's complete acceptance
checklist; before delivery, attach evidence to each applicable item. Do not
narrow that checklist to the component just implemented, waive missing operator
flows, or substitute a trait, database, fixture or document for a working feature.
Earlier implementations and ADRs are evidence of current behavior, not permission
to bypass a newer user requirement. These instructions are mandatory review gates;
do not imply automated enforcement exists unless its actual checks are present.

**Every pass must use the [development checklist](docs/development-checklist.md)
and create or resume a [pass story](docs/stories/README.md) before implementation
edits.** Use [the template](docs/stories/TEMPLATE.md), link the full parent
acceptance contract, and write strict observable criteria and the smallest
sufficient gate before setting Ready. Record scope changes before dependent edits
and attach evidence to each applicable criterion/gate before closure. A Ready
story/design must be presented for discussion and explicitly approved before
development under the [design approval gate](rules.md#technical-design-discussion-and-approval-gate).
Record the approved revision, scope and approval evidence; no approval by silence
or blanket roadmap authorization. Routine steps within that approved design need
no repeated approval. These are review instructions, not automated enforcement.

**Every story must also link a separate [technical design](docs/designs/README.md)
before implementation.** Use [the design template](docs/designs/TEMPLATE.md),
link the design back to the story, and map specific applicable ADR decisions to
the proposed implementation, alternatives, risks and acceptance evidence. Story
Ready requires design Ready and resolution of material ADR conflicts/decisions.
Every technical document must include an explanatory diagram under the
[diagram contract](rules.md#technical-documentation-diagram-contract); designs
cannot mark diagrams N/A. Check diagram consistency and record rendering evidence.
Keep the as-built design current. Documentation-only work may be concise but is
not exempt; neither designs nor historical ADRs waive current user requirements.

**All AI-assisted contributors and tools must follow the canonical
[AI_PLAYBOOK.md](AI_PLAYBOOK.md).** It links the rules, checklist, story/design
contracts, ADRs and roadmaps and defines tool-independent startup, handoff and
closure. Verify instructions are actually loaded; no automatic cross-client
compliance or enforcement is claimed. Thin tool entry files point to that same
playbook instead of maintaining separate policy copies.
