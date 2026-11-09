# PASS-2026-11-09-003 — Connection setup

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Full acceptance remains open.
Parent: [002 web workspace](2026-11-09-002-web-operator-workspace.md), complete
WEB01–WEB12 and configuration/plug-and-play contracts apply without reduction.
Design: [connection setup r1](../designs/2026-11-09-003-connection-setup.md).

## Outcome, baseline and scope

As an operator I open Configure → Add connection, choose an installed adapter and
establish a usable source without guessing trust requirements. Reuse the current
setup draft, explicit identity/trust review and test mechanisms. Current registry
only proves OPC UA setup; a descriptor alone does not establish an installed host.
Parent 002 records verified branch/HEAD/origin and protected existing edits/state.
No runtime changes in this documentation pass. Wizard stays inside the six-view
shell; it does not replace the app or impose PLC fields on business resources.

## Acceptance

| ID | Given / when / then | Evidence required; result |
|---|---|---|
| SET01 | Installed adapter chosen → declared fields, capabilities and secret/trust references render without vendor switches. Unsupported discovery/actions explain alternatives. | Installed independent/native/external adapters per claimed class; Pending. |
| SET02 | Test needs third-party approval → explain both trust directions, provide public certificate/fingerprint and safe next action; no auto-trust. | Real secured disposable source plus HTTPS profile where shared reuse claimed; Pending. |
| SET03 | Back/cancel/route switch/reopen → recover retained draft without implicit save, trust or activation. Changed settings invalidate prior test/review. | Browser + backend exact-revision/CAS checks; Pending. |
| SET04 | Successful test → discover or declare resources, hand selection to Configure; explicit reviewed activation yields actual sealed source evidence after reopen. | Fresh and established workspace end-to-end; Pending. |
| SET05 | Refusal, timeout, cancellation, invalid manifests, duplicate identities or failed activation → actionable state, no false success and prior active config preserved. | Focused failure fixtures and readback; Pending. |

## Ownership, safety and scoped gate

Adapter owns schema/protocol handshake; shared host owns identities, budgets,
secret refs, cancellation and reviewed updates. UI presents bounded jobs; no
credential store or second lifecycle engine. Tunables use owner-declared schema,
file/common-UI action and activation semantics; fixtures contain no real secrets.

```mermaid
flowchart LR
    ADD["Configure: Add connection"] --> DECL["Installed capabilities and settings"]
    DECL --> REVIEW["Explicit identity / trust review"]
    REVIEW --> TEST["Bounded test and discovery"]
    TEST --> F1["Configure: choose data and reviewed activation"]
```

SET01–SET05 map to parent WEB02/07/08/09/10; full parent remains binding. Gate:
affected setup service/UI validation, stale/cancel failures and one disposable
normal browser flow; second-consumer proof only for corresponding shared claim.
Pinned scoped Rust fmt/Clippy/tests if Rust changes; focused frontend tests only.
No default full suites. All evidence Pending; no completion claim. Diagram structure
and links checked for design preparation; rendering not inspected.

## First executable review slice — current status

The approved implementation now exposes this workspace through the native local
web shell. See the [parent evidence record](2026-11-09-002-web-operator-workspace.md#first-executable-review-slice)
for exact implemented paths, tests and qualification gaps. This child is **not Done**;
its numbered criteria above retain the complete required workflow.
