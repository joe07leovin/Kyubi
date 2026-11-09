# PASS-2026-11-09-001 — Judge the operator journey before rebuilding it

Status: Design review; production development not approved.

## Story and parent acceptance

As a new operator, I need to understand connection, selection, context, activation
and evidence without a pipeline canvas or a manual of keyboard commands.

Design: [r1](../designs/2026-11-09-001-operator-ux-groundwork.md).
Parents: [delivery roadmap](../delivery-roadmap.md), [PASS-009](2026-11-08-009-tui-visual-contract.md),
[configuration audit](../configuration-audit.md), [integration roadmap](../integration-roadmap.md),
and the complete [configuration/plug-and-play contracts](../../rules.md).
None of those parent outcomes is closed by a prototype.

## Baseline, authorization and scope

- Verified main at 018eac75512c86dd6aa2c8b98c30522c0a3012d9; origin
  ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git.
- Preserve existing settings.rs modification and user-owned tools/local-demo.ps1.
- User rejected the delivered visual outcome: crowded text, weak hierarchy,
  unreadable dim labels and confusing status. PASS-009 functional evidence remains
  historical evidence, not successful user acceptance.
- User approved starting groundwork after a proposal to pause implementation,
  inventory existing capabilities and explore one clickable operator journey.
- This pass prepares design artifacts only. No product code, backend, new service,
  Docker/Cargo run, device access, credentials, trust grant or workspace changes.
- Production UI choice, web security/packaging and architecture changes await a
  separately presented design and explicit approval. No blanket approval inferred.

## Ownership, reuse, variation and safety

The interactive preview is isolated presentation with representative screenshot
data. It cannot call WorkspaceIo, StatusRead, EvidenceRead or device APIs. Proposed
product screens must eventually reuse those boundaries, not implement policy in
the browser. Protocol and vendor trust rules stay in adapters; shared host owns
configuration and execution invariants. Business connections remain a separate,
unfinished capability, not a renamed OPC UA form. No new shared capability claimed.

Prototype literals are design fixtures/layout values, not production settings.
No persistent data or WAL format is affected. Simulation labels apply to every
test/activation; no success implies a real certificate or runtime decision.

## Acceptance and smallest sufficient gate

| ID | Observable outcome | Evidence / result |
|---|---|---|
| AC01 | Inventory distinguishes working foundation, incomplete operator capability and proposed replacement, with source links. | Design inventory; source inspection at baseline. |
| AC02 | Click through connection, data, context, review and evidence; back retains edits and selection can be cleared. | Local preview; interaction checks recorded below. |
| AC03 | Trust waiting/failure, search empty, missing required context and stale evidence remain actionable, not false success. | Local scenario and validation branches. |
| AC04 | Observed scale is 5,444 workspace rows; representative sample is labelled and never presented as a full imported catalogue. | Preview fixture/provenance label. |
| AC05 | No raw JSON, canvas, predictive features, silent schema choice, real writes or auto-trust. Draft and simulated activation are distinct. | Source/static review. |
| AC06 | Calm hierarchy, readable secondary labels, bounded details and one primary action per step can be judged before implementation. | User visual review pending; not an accepted UX claim. |
| AC07 | Story/design link ADRs and explanatory diagram; production migration remains unapproved. | Document/link checks; rendering limits recorded in design. |

Only local document/link/whitespace and preview syntax/interaction checks apply.
Rust/platform/Docker gates are N/A: no production code or runtime changed.
No full-workspace or ignored tests authorized or needed. Device/hardware, assistive
technology, final visual acceptance and real backend flows are not qualified.

## Evidence and closure

Preview: thread-owned `kyubi-operator-journey.html`; matching review source at
[designs/prototypes](../designs/prototypes/kyubi-operator-journey.html).
Production implementation remains paused. This is a review checkpoint, not
configuration closure, generic business setup or a finished UI migration.

Review gates: scope/ownership, agnosticism, reuse and safety PASS by design-artifact
boundary; production configuration/extensibility/compatibility N/A (unchanged).
User UX acceptance PENDING. Local Edge headless checks passed: certificate waiting,
endpoint refusal, simulated success, clear selection, empty search, absent schema,
unsupported company import, required fields, retained edits, draft save and explicit
activation. All five screens checked for horizontal overflow at 1024/736/320px;
no page errors or network requests. AC02–AC05 verified for the preview only.
AC01/AC07 source/link/whitespace checks passed. AC06 awaits the user's judgment.
Connection and evidence screenshots captured locally; connection screenshot
visually inspected. This does not qualify the host renderer, accessibility,
production flow or all visual states. Mermaid rendering remains uninspected.
The first test launch lacked Playwright's downloaded browser; reused installed
Edge successfully without downloading anything. No Rust or Docker tests ran.
Delivery comprises documentation and the isolated preview source only.
No product feature tag is warranted for a design review.
