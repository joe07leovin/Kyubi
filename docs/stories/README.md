# Development pass stories

Before each pass, read [rules.md](../../rules.md), the
[development checklist](../development-checklist.md), applicable instructions and
the parent task's complete acceptance contract. Then create a story here from
[TEMPLATE.md](TEMPLATE.md), before implementation edits. This includes fixes,
features, refactors, tests, tooling and documentation. A resumed pass updates its
existing story; do not create another story merely because a chat restarted.

Use `YYYY-MM-DD-NNN-short-title.md` with a matching stable `PASS-YYYY-MM-DD-NNN`
ID. Choose the next unused filename for that date; never overwrite an earlier
story or invent historical verification. The files and Git history are the pass
records; no separate tracking service or duplicate milestone index is needed.

## Contract before implementation

Record the user outcome, actual entry point/current evidence, scope/non-goals,
ownership/reuse/variation, risks, numbered acceptance criteria and the smallest
sufficient gate. Each criterion must state observable behavior and how it will
be verified. For a small change this can be brief; sections may be marked not
applicable only with a concrete reason. Identify the existing parent task and
its complete acceptance criteria, including configuration/plug-and-play contracts
where applicable. Do not replace the user's full outcome with a component-only
definition of done. Record which parent criteria this pass satisfies and which
remain unfinished.

Each story must link its own separate [technical design](../designs/README.md)
with a backlink and specific ADR-conformance/acceptance mapping. Use
[the design template](../designs/TEMPLATE.md); read applicable ADRs/amendments,
resolve material conflicts or needed decisions, and document the proposed approach
before implementation. Keep as-built decisions and source/evidence links current.

Set story/design Ready for discussion only when the contract/test scope and ADR
review are prepared. Present the design revision/diagram, scope, alternatives,
risks and acceptance; mark Awaiting approval. Development requires explicit user
approval under the [approval gate](../../rules.md#technical-design-discussion-and-approval-gate).
Record approver/date/message, approved revision and scope in both records. Blanket
roadmap authorization or silence is not design approval. Documentation-only work
still needs its concise design; no automatic approval exception is introduced.

```mermaid
flowchart LR
    DRAFT["Story and separate technical design"] --> READY["Ready for discussion"]
    READY --> WAIT["Presented: Awaiting approval"]
    WAIT --> APPROVED["Explicit approval recorded"]
    APPROVED --> WORK["In progress within approved design"]
    WORK --> VERIFY["Verified acceptance / scoped delivery"]
    WORK -->|"material change"| WAIT
```

The nodes are contributor workflow states; they do not authorize runtime commands.

## Execution and closure

1. Set In progress and follow the common checklist. Keep one coherent outcome.
2. If evidence changes the scope, record the finding, necessary change, acceptance
   impact and gate adjustment before dependent edits. Do not silently weaken or
   delete acceptance criteria. Track unrelated findings in their existing parent
   backlog; do not expand this pass automatically or hide a required dependency.
3. Record criterion results as VERIFIED, NOT APPLICABLE with a valid reason,
   UNFINISHED or BLOCKED with the actual dependency. Add concrete evidence and
   distinguish unit/render/backend/normal workflow/hardware/platform qualification.
   A fixture, stored value or trait is not proof of a working operator feature.
4. Record every rules.md review gate as PASS, NOT APPLICABLE with reason, or
   BLOCKED. Failed/missing required checks prevent a completion claim.
5. Set Verified only when every required criterion/gate passes. Set Done after
   the scoped commit and verified private delivery. If delivery alone is blocked,
   use Delivery pending and name the local commit and reason; existing local-commit
   authorization remains valid. Do not claim a push or a milestone closure.
6. Preserve evidence/qualification limits and carry unfinished parent criteria
   forward. Prepare/present the next authorized design; await approval before
   development. Routine steps within approved scope need no repeated approval.

Statuses: Draft → Ready for discussion → Awaiting approval → Approved → In progress
→ Verified → Done. Use Blocked for an
actual missing dependency and Delivery pending for verified local work awaiting
delivery. Do not label ordinary test execution as a blocker.

The closing story can reference its containing commit instead of embedding its
own not-yet-existing hash. Record verification before committing; confirm private
push/reachability and report the actual hash after delivery. A committed Verified
record plus that verified delivery is Done; no extra administrative commit or
rewritten history is required merely to insert a self-reference. A pending or
failed push is still Delivery pending, never Done.

These are mandatory human/agent review instructions, not automated enforcement.
No hook, CI validator or scheduler is implied. Record actual commands, exit
statuses, log locations and tracked process/session IDs when work runs in the
background; a running process is not completed evidence or an automatic resumption
promise. Report useful progress, not repeated claims that checks are running.
