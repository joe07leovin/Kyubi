# PASS-2026-11-09-010 — Usable web workspaces and explicit context

Status: R1 repair implemented with scoped verification; user visual review pending.

## Story and parent acceptance

As an operator, I need compact, aligned workspaces that make connections,
business records/requests and ontology relationships understandable without
duplicated controls, raw error walls or permanent split-detail layouts.

User report: screenshot of Configure plus application walkthrough; alignment,
connection failure, vertical waste, unnecessary scrolling, repeated two-lane
layouts, F-key labels, full-width errors, missing consistent SVG icons, unclear
Business records/requests and connection filters, and flattened Ontology.
Entry: `kyubi web`, existing selected workspace, all six named workspaces.
Design: [010 r1](../designs/2026-11-09-010-web-usability-and-context.md).
Parents: [002 WEB01–WEB12](2026-11-09-002-web-operator-workspace.md),
[003 setup](2026-11-09-003-connection-setup.md),
[004 Configure](2026-11-09-004-tag-catalogue-and-configuration.md),
[007 Business](2026-11-09-007-business-resources-and-actions.md),
[009 Ontology](2026-11-09-009-ontology-and-knowledge.md), and complete
[rules](../../rules.md) configuration/plug-and-play contracts. This repair does
not waive their unfinished schema, hosting, command or document workflows.

## Baseline evidence and scope

Verified main, HEAD 4ee3989d373e63de3af03e363646f7bab64e7e1d,
origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve the existing
settings.rs edit, user tools/local-demo.ps1, all saved connections, drafts,
credentials, trust and WALs. Root AGENTS/CLAUDE, rules/playbook/checklist, Windows
guide and ADR0017/0028/0030/0036 read for this investigation.

Evidence from source and screenshot:
- Configure repeats connection chips and a source dropdown; wrapping chips grow
  with connection count. Shared content-grid/wizard-layout reserve a second lane.
- Page padding/title/description/actions/connection rows precede the catalogue;
  table max-height adds an inner scroll inside an already scrolling document.
- Message renders raw adapter errors full-width; the reported text repeats the
  same failed OPC UA address and socket cause.
- Read-only network checks: port55166 has no listener. Docker's running
  kyubi-demo-plc publishes 127.0.0.1:50000; MQTT publishes18830. No container,
  endpoint or trust change was made. This establishes a refused endpoint now,
  not a general certificate or protocol failure.
- Business is Evidence with a Boolean flag, starts on raw chain, has free-text
  filtering but no exact connection control or request/resource navigation.
  It requires manual search continuation for sparse records.
- Ontology reference serializes parent/rules as human strings and React splits
  on punctuation; typed graph relationships are absent from the web projection.

Scope: shared layout/feedback/icons, connection selection and honest diagnosis,
Business resource/request read views and exact connection filtering, typed
read-only ontology graph with accessible relationship alternative. Rust remains
authoritative; no new device writes, automatic trust, endpoint substitution,
pipeline canvas, prediction, installer work or wholesale runtime refactor.

## Design discussion and approval

Design r1 presented on 2026-11-09 and approved by the user’s “proceed” reply;
earlier parent approval is not used to infer acceptance of this revised UX.
Implementation followed that recorded approval. Routine work after approval needs no repeated
permission; material scope/safety changes return for discussion.

## Ownership, configuration and safety

React owns layout/selection/alerts/graph presentation. Rust owns exact identities,
query filtering, bounded progress and typed ontology projection from actual data.
Reuse existing WorkspaceIo, EvidenceRead, ontology definitions/effective rules,
revision actions and transport admission. No adapter/vendor name checks in UI.
Source repair remains an explicit reviewed change through existing settings;
unavailable endpoints do not authorize replacing them with another simulator.

All spacing, typography, icon paint/dimensions and graph geometry defaults belong
to the central theme. Existing page/query/selection budgets remain authoritative;
new traversal limits, if needed, must be declared in the existing web policy with
file/UI validation, restart and non-default consumer evidence. No inline CSS,
runtime CSS-in-JS or style-writing graph/positioning dependency. Immutable SVG
path data and graph coordinates are geometry, not component paint overrides.
Original hashes, chain/source identities, command approvals and readback remain
unchanged. No mutation is added by a Business request-history view.

## Acceptance fixed before implementation

| ID | Observable acceptance | Focused evidence | Result |
|---|---|---|---|
| UX01 | All six named workspaces align on a shared content grid; F1–F6 labels disappear. Header/actions remain compact; list + permanent empty detail lane and setup side notes disappear. Details open on demand with back/close and retained filter/selection. | Populated/empty/error screenshots and keyboard flows for each workspace. | Pending |
| UX02 | Connections use one searchable selector, not wrapping chips plus a duplicate dropdown. Many connections do not push the catalogue down. At desktop test viewports, heading, toolbar and first data rows are visible without scrolling through setup prose. | Vary connection counts independently (2/40/400 fixtures), long names, narrow viewport; no fixed product cap claim. | Pending |
| UX03 | Each main view has one intentional vertical scrolling region; no simultaneous outer-page and short table scroll. Sticky headings do not cover the first row. Details/forms adapt at small viewports without clipped actions or horizontal page overflow. | Desktop1440×900, laptop1280×720, narrow390px and zoom checks; fixture dimensions are test inputs. | Pending |
| UX04 | Errors appear as compact labelled alert tokens with severity/count and an explicit accessible Details action; critical validation remains beside its field. Full evidence/cause is available on demand, never silently truncated or auto-dismissed. | Short/long/repeated errors, keyboard/accessibility state, preserved edits. | Pending |
| UX05 | Navigation and important actions use one consistent local SVG icon family with text labels/tooltips and decorative accessibility treatment. Paint/size/stroke follow tokens; no emoji/Nerd Font dependency, inline styles or external icon requests. | Source guard, Jest accessibility and actual DOM/network checks. | Pending |
| CON01 | Refused connection identifies exact selected source/endpoint, failed operation, next checks and explicit retry; stale/configured/connected remain distinct. No automatic endpoint/security change. Current simulator port mismatch is explained. | Reproduce refused55166 and disposable reachable simulator check if available; preserve configured original bytes. | Pending |
| BUS01 | Business has explicit Resources and Requests/history views. Resources filter by exact connection identity and adapter-defined kind/status; requests distinguish vendor work resources from Kyubi command history. Changing filter resets cursor/selection, prevents stale response replacement and preserves source/chain identity. | Two distinct source fixtures including colliding external IDs and actual WAL read path; no OpenMAINT-only UI. | Pending |
| BUS02 | Business defaults to useful matching records without manual repeated Continue. Bounded cancellable progress distinguishes searching, no records, unavailable and failed read. Filters are applied at the Rust reader, not only to the current browser page; counts state their scope. | Sparse/interleaved WAL, bounded multiple windows, cancel/switch source, empty/unavailable chain. | Pending |
| BUS03 | Selecting a resource/request shows clear source, kind, external/request ID, status/stage, recorded/source time where supplied, source revision and structured fields; evidence/technical hashes are secondary expandable details. No raw JSON or invented current status. | Actual typed records and fallback/missing-field cases; preserve original references. | Pending |
| ONT01 | Ontology opens as an actual directed relationship graph, not the reference table. Nodes/labelled edges represent real inheritance/rules with stable typed identity, direction and provenance; no inferred relationships from similar names or parsed display strings. | Typed backend fixtures and configured ontology; absent/cyclic/unavailable input fails visibly. | Pending |
| ONT02 | Search/select focuses a bounded useful neighbourhood, with keyboard node navigation, zoom/fit controls and on-demand detail. Large graphs cannot grow the DOM or layout unboundedly. An explicit accessible relationship list remains available, but is not the default view. | Small/large/disconnected graph fixtures, capacity refusal, long labels, both themes and no-inline DOM checks. | Pending |
| SAFE01 | Existing drafts, mappings, trust, WAL and original source IDs survive. No write permission, automatic retry, silent endpoint rewrite or unrelated file change. | Disposable fixtures; before/after hashes on protected originals; scoped diff review. | Pending |

```mermaid
flowchart LR
    REPORT["Screenshot and real workflow failures"] --> SHARED["Compact layout / alerts / SVG family"]
    SHARED --> CONNECTIONS["Single connection selector and explicit failure state"]
    SHARED --> BUSINESS["Business resources / requests and exact source filters"]
    SHARED --> GRAPH["Typed ontology graph and relationship alternative"]
    CONNECTIONS --> PROOF["Scoped Jest / Rust / actual browser evidence"]
    BUSINESS --> PROOF
    GRAPH --> PROOF
```

## Smallest sufficient gate and closure

Before implementation, use this checklist and linked approved design. During
work, focused Jest interaction tests for changed shared components and views;
TypeScript/style guards/build; Rust filters/projections only if changed; pinned
fmt and affected-crate all-target Clippy. Native browser rehearsal from kyubi web
with disposable state across the six workspaces, both themes, named viewports and
many-connection fixtures. No full-workspace/ignored/Docker suites. Docker simulator
read-only rehearsal is separate and scoped; writes/trust changes require their
existing explicit review. Record logs/results per criterion, not a giant new suite.

Preparation gates: scope/ownership and source investigation PASS; diagram/source
structure checked, rendered Mermaid not inspected. Runtime gates NOT RUN because
no implementation is approved or edited. All ACs Pending; no completion claim.

## Explicit implementation approval

2026-11-09, user: “proceed”, in reply to the presented story and technical design r1. Approved the complete proposed UX repair scope and acceptance. Routine implementation and scoped checks proceed; no approval of unrelated work inferred.

## Execution evidence — approved r1 implementation

Shared shell/theme/icons/alerts, the single searchable selector, on-demand details,
Business filtering/resource/request views and the typed ontology graph have been
implemented. Draft Save/Review actions sit beside catalogue selection rather than
after a long page; meaning/review use native dialogs with retained field scope.
Graph routes between the same nodes are grouped for display without losing typed
relations/origins in details or the relationship alternative. Success tokens name
the result and restart requirement, rather than hiding success behind “Information”.

Scoped evidence so far:
- TypeScript noEmit and source AST/SCSS/external-asset guards PASS.
- Twelve selected Jest tests across Configure, workspace UX and style contracts
  PASS: data/ux010-jest-final.log. Explicit page selection/clear, retained original
  edit scope, setup back retention, failure/loading/empty/review confirmation,
  bounded 400-connection picker, exact Business filters, sparse scan/pause, SVG
  directed labels and keyboard navigation. Shared-route label grouping regression
  PASS: data/ux010-graph-regression.log (then carried into final scoped run).
- Rust exact-source filter and graph neighbourhood tests PASS:
  data/ux010-rust-tests.log; configured-corrupt ontology refusal PASS:
  data/ux010-ontology-tests.log. Two-source generic structured-field/WAL fixture
  PASS: data/ux010-business-tests.log. These are read fixtures, not live vendor
  mutation or two independent installed-adapter qualification.
- Affected kyubi-web/kyubi-bin all-target Clippy with -D warnings PASS:
  data/ux010-clippy.log. Explicit entry.rs rustfmt follows composition includes;
  cargo fmt --all --check plus entry.rs check PASS. Same pinned toolchain, target,
  two jobs, incremental-off and Docker-test-skip settings. No ignored/full workspace.

Diagnosed checks before reruns: newly inserted non-UTF8 punctuation was replaced;
fixture construction was corrected to actual RecordRef/Hash32/CommandId APIs;
Windows canonical parent comparison fixed a fixture guard without weakening its
new-directory/workspace boundary; generic field labels needed their owned string
buffer; Clippy required collapsing one conditional and moving a helper before
its test module. No allowances were added to production code to hide failures.

Browser rehearsal uses the real installed executable, marked isolated settings/
state and original protected-file hashes. The fixture contains two source IDs with
one colliding external ID, 600 preceding telemetry observations and actual recorded
request/approval events. First browser attempts exposed remaining hidden F-label
text, a selector that ignored resource-kind cell text, overlapping multi-relation
labels and a success message waiting inside a closed disclosure. Those were
diagnosed and corrected. The final native result is recorded separately below;
failed earlier runs are not claimed as successful.

Scope/ownership/coupling/reuse/safety PASS for these affected paths; no protocol
switch, WAL encoding, credential/trust, permissions or write dispatch was added.
Configuration PASS for reuse of captured bounds and central theme/geometry assets,
not repository-wide closure. Full adapter installation, company schema approval,
Business write-back, persistent evidence indexing and Nexo remain parent work.
No user setting, original mapping or saved endpoint was silently rewritten.


## Final scoped acceptance evidence

| Criterion | Evidence and qualification |
|---|---|
| UX01 | All six native pages rendered; names/SVGs replace F markers; existing two-lane wrappers removed; detail/edit/review use labelled native dialogs. Configure retention/confirmation Jest regressions pass. Visual screenshots inspected; user visual acceptance remains separate. |
| UX02 | One picker; closed list bounded to captured page budget; 400-connection Jest fixture searched/chosen by exact ID. Selected long IDs ellipsize with full title and wrapping popup entries. Native catalogue toolbar/first row visible at laptop viewport. No universal source-count guarantee. |
| UX03 | Native 1280×720 first-row/root-scroll assertions and 1440/1024/390 width checks; graph zoom/fit changes/restores its viewBox. Save/Review stay with catalogue controls, not after all rows. Broad OS/browser zoom and accessibility audit are not claimed. |
| UX04 | Original refused55166 error reproduced through native discovery; compact closed alert retained full operation/source/diagnostic disclosure. Each error token represents one current failed action, with count derived from that controlled incident, not a guessed count of nested causes or a global alert backlog. Success summary explicitly names saved/restart state. |
| UX05 | Local SVG family, token-owned sizing/paint/stroke, labelled controls. Source AST/SCSS and actual DOM/no-external-request checks pass; no font dependency or new UI library. |
| CON01 | Source demo-plc-2 and exact55166 diagnostic verified from normal discovery. Read-only network/container evidence shows55166 unavailable, simulator50000 available. No saved endpoint/trust change; restoration of that missing source is a deployment action, not silently performed. |
| BUS01 | Native fixture resources from cmms-a/crm-ab with same external ID; exact connection filter returns only selected source; changing history view and cursor exercised. Dataset-scope filtering is additionally supported. No vendor-name branch in new UI/filtering. |
| BUS02 | Two business records after600 telemetry observations surfaced without manual Continue; native reader budgets/cursors preserved; Jest auto-advance/pause and exact Rust filter pass. This remains session indexing, not persistent evidence indexing. |
| BUS03 | Native resource detail shows generic status field and original identity; request/approval history visible from real sealed fixture events. Technical hashes/payload previews are secondary. Foreign/missing request source is explicitly unrecorded, not inferred; a fully joined command timeline is not claimed. |
| ONT01 | Actual configured graph contains directed inheritance/rule edges; Rust typed projection retains IDs/origins/version and rejects configured corruption/unknown focus; no display-string parsing or guessed links. |
| ONT02 | Native SVG/zoom/fit, bounded visual neighbour pages and relationship alternative; Jest keyboard selection and shared-route label regression; Rust200-node fixture retains page limits/origin and signals truncation. Theme captures paper/ink. Full graph editing/document links remain parent work. |
| SAFE01 | Original channels config, workspace draft and settings DB hashes unchanged in native rehearsal. Writes confined to marked fixtures; no device writes, trust grants, original WAL mutation or unrelated file staging. |

Rules gates: scope/ownership, agnosticism/coupling, reuse, affected configuration,
safety/compatibility and scoped verification PASS with evidence above. Adapter
package extensibility N/A to this read/presentation repair; parent host milestone
still OPEN. Security/resources preserve existing local session/origin/bounds,
plus bounded graph and business previews; no remote or soak qualification. UX
implementation is delivered for review, not declared user-accepted. Documentation
links/diagram structure pass; rendered Mermaid not inspected. Delivery identifies
this coherent repair only; no full product/release tag or parent completion claim.

Native result/log and protected-file evidence: data/ux010-browser/review-delivered/result.json
and data/ux010-browser-delivered.log. Screenshots there include Configure, setup,
Operate, Inspect, Business resources/details/requests, Model, Ontology and ink theme.
The prior fully passing rehearsal is data/ux010-browser/review-verified/result.json.
Final counted-token regression: data/ux010-token-regression.log. Scope remains the
approved010 r1; unimplemented wider child workflows were not marked Done.

Final delivered-binary browser run PASS (data/ux010-browser-delivered.log); no owned test server remains running. The PATH kyubi executable was rebuilt after the user closed the old process. Start kyubi web again for the repaired app; an old browser tab retains the prior served bundle until a new session is opened. Original selected workspace and files remain unchanged.
