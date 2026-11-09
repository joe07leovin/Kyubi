# DESIGN-010 r1 — Compact workspaces, useful Business and ontology graph

Status: Approved r1, as-built repair verified; user visual review pending.
Story: [010](../stories/2026-11-09-010-web-usability-and-context.md).
Parent: [002 architecture and complete WEB acceptance](2026-11-09-002-web-operator-workspace.md).
Baseline: main4ee3989, private joe07leovin/Kyubi, 2026-11-09.
Protected work and exact acceptance are in the story; no broader child closure.

## Discussion and decision

User requests application-wide corrections after using the first review copy.
The presented r1 was explicitly approved by the user’s “proceed” reply. The prior approved web
direction remains, but the permanent two-lane presentation is rejected. No new
predictive feature, visual pipeline canvas or framework migration is proposed.

## Actual causes and ADR conformance

Configure has wrapping connection buttons plus a repeated dropdown; main padding,
title prose and action rows consume vertical space. table-wrap max-height creates
nested scrolling. content-grid and wizard-layout reserve permanent detail/help
columns. Message exposes full nested adapter strings. Business is a raw evidence
reader with a flag, not a useful resource/request view. Ontology projection already
has inheritance/rules in Rust, but turns them into strings before React receives
them. Styling alone cannot reconstruct those semantics safely.

| ADR | Constraint applied here |
|---|---|
| [0001](../adr/0001-hexagonal-architecture.md) | Presentation DTOs and transport queries stay outside core protocol behavior; reuse existing inward-facing ports. |
| [0017](../adr/0017-ontology-inheritance.md) | Actual parent/inherited rule identities drive edges; description and synonyms do not automatically inherit or create links. Existing proposed future evidence weights remain unimplemented. |
| [0028](../adr/0028-read-only-evidence-browser.md) | Bounded original chain-aware reads, original identities and no writer/repair. Filter/progress changes reuse this reader; no second WAL parser or permanent store. |
| [0030](../adr/0030-business-workspace-and-actions.md) | Business sources/kinds/actions remain adapter-defined; observations are not current vendor state; history is not approval or dispatch. |
| [0036](../adr/0036-web-primary-operator-interface.md) | Bundled web, central theme, no-inline styles, six named workspaces, Rust authority, existing TUI retained. Remove visible F labels only. |

No new architecture ADR is needed: this corrects the presentation and read
projections within these boundaries. No custom schema, WAL encoding, credential
authority or action-approval contract changes. New material findings return for
review rather than silently widening implementation.

## Proposed layout and interaction

One main workspace surface fills the available width. Keep a compact named
navigation rail; remove F-key markers and redundant page breadcrumbs/descriptions.
Use a shared header baseline, consistent action alignment and compact semantic
sections. Each workspace owns one primary vertical scroll region. At desktop the
data region consumes remaining height; no simultaneous document/table vertical
scroll. At narrow/zoomed layouts use normal document flow with a single vertical
scroll and deliberate horizontal table scrolling only when required.

Replace Configure chips plus dropdown with one searchable connection selector
showing exact ID, concise observed status and count scope. Its result list is
bounded/searchable rather than growing the page with every configured source.
Connection detail/test settings open on demand. Setup help becomes contextual
disclosure alongside each stage, not a permanent second column. List selection
opens a labelled detail drawer or full detail view at narrow sizes; closing returns
to the same filter, page and explicit selection. Drawers trap focus only while
modal, restore focus and close safely without discarding edits.

Compact alert tokens show severity, a short factual summary and details action.
The details view exposes full cause, affected source/operation and safe next steps;
large repeated protocol causes do not dominate the page. Field errors stay next
to fields and link to the alert; critical errors are never only a disappearing
toast. Alerts are not auto-dismissed. Existing error strings remain diagnostic
evidence; protocol-specific diagnosis stays adapter-owned. Never classify trust,
authentication and transport refusal as the same failure or suppress uncertainty.

Use local repo-native SVG symbols with consistent stroke geometry and semantic
classes for navigation, search, filter, add, retry, expand, info, alerts and graph
controls. Keep labels on primary actions. SVG path data is immutable artwork;
theme owns paint/size/stroke. No icon-font dependency, raster workaround, external
fetch, inline style or runtime CSS injection. “Isomorphic” in the report is treated
as a consistent SVG family, not permission to impose decorative isometric drawings.

```mermaid
flowchart TB
    APP["Shared compact shell and alerts"] --> SELECT["One connection selector"]
    APP --> LIST["Single primary table / form surface"]
    LIST -->|"Explicit open"| DETAIL["On-demand detail; same selection retained"]
    APP --> B["Business resources and requests"]
    APP --> G["Ontology neighbourhood graph"]
    B --> Q["Rust exact identity filters / bounded reader progress"]
    G --> T["Rust typed terms / inheritance / rule edges"]
    Q --> E["Existing EvidenceRead and chain identities"]
    T --> O["Existing ontology and effective rule definitions"]
```

This is application presentation; no graph edge represents an executable pipeline.

## Business data and query contract

Do not just restyle Evidence with business=true. Business uses shared low-level
loading/query/selection components but owns its resource/request presentation.
Resources show observed work orders, assets or other declared kinds; Requests
shows actual recorded command intent/stages and explicitly distinguishes those
from a vendor's service-request resource. Do not call every record a request.
If no request chain exists, show a purposeful unavailable/empty state and retain
resource access; never fabricate requests or enable unfinished dispatch.

Use scope + instance + entity + external ID for resource identity; command ID plus
chain identity for requests. Connection/kind/status controls pass typed filters to
Rust with expected query generation/cursor bindings, not ambiguous substring
search or client-side filtering of one page. Reuse the existing original reader
and session index; extend its neutral filter contract only as needed, preserving
all callers. Bounded cancellable scanning advances automatically while searching
for matching business records; show progress/watermark, scan completion and
capacity refusal. Do not implement a tight client loop, unbounded WAL scan, false
global count or another permanent indexing service in this UX correction.

Resource details lead with human-readable fields, status and source provenance;
commands lead with requested action, target, actor/approval/stage/outcome/readback
only where actually recorded. Technical envelope/hash information is expandable.
Existing typed links remain chain-bound; missing/foreign refs are unavailable,
not silently mapped to the same sequence on another chain. Mutating business
actions remain the separately required child workflow; this repair adds no write
permission and does not claim that workflow is complete.

## Ontology read model and graph

Add an explicit typed read projection at the web boundary from existing Rust
ontology data: stable node ID, kind, label, description and provenance; edge ID,
source/target IDs, relation type, rule origin and source revision where known.
Populate directly from terms/parent/effective rules. Never parse current formatted
detail strings or infer links from labels. Preserve existing reference callers.

Default view is a searchable directed neighbourhood graph. Classes/measures have
distinct semantic appearance; labelled edges distinguish is-a, required, allowed,
prohibited and part relationships actually defined in the ontology. Selecting a
node reveals definition/provenance and its bounded neighbours. Fit/zoom, keyboard
selection and an explicit relationship-list alternative remain available.
No fabricated asset/ticket/manual links where current data supplies none.

Prefer a deterministic SVG layout without a dependency: geometry is derived from
typed adjacency, theme-owned node sizing/gaps and a bounded selected neighbourhood.
SVG coordinate/viewBox attributes are structural geometry, not inline CSS.
Theme owns all paint, typography, spacing defaults and selected/focus states.
If a layout dependency is later necessary, inspect its actual style behavior and
resource bounds first; no React Flow/CSS-in-JS exemption is approved. Avoid a
force-directed simulation and unstable moving labels. This is useful topology,
not a claim that rendering the whole ontology at once is understandable.

## Settings, security and verification

Reuse web policy page/query/selection budgets. New graph-node/edge/traversal or
scan-work budgets, if the existing contracts cannot bound those dimensions, must
be typed positive settings in the owned asset/schema, same file/UI review action,
documented units/authority/restart and tested non-default consumers. No new store,
silent fallback or component literals. Central theme may have static defaults;
components inherit them. No automatic endpoint changes to hide the current
55166/50000 mismatch. No trust/credential changes to pass the rehearsal.

Implement in dependency order within this approved repair: shared shell/alerts/
icons, Configure/setup, Business reader filters/projections, Ontology typed graph,
then actual populated browser recheck across the six views. Reuse one existing
Cargo target, pinned toolchain, two jobs/incremental-off, Docker tests skipped.
Focused Jest tests cover alert disclosure, selector scale/retention, details/focus,
filter changes/stale reads and graph navigation. Rust tests cover exact source
identity/filter/cursor and typed graph provenance where changed. No whole-suite
or whole-workspace test expansion without a concrete interaction/failure reason.
Native browser checks the actual backend with disposable state and named viewport
fixtures; no-inline source/DOM checks and protected-original hashes are required.
See the story for all acceptance IDs; a clean screenshot alone is insufficient.

Diagram structure/links and source boundaries reviewed; rendered Mermaid not
inspected. This is r1 for discussion, not an as-built claim or code approval.

## Explicit implementation approval

2026-11-09, user: “proceed”, in reply to the presented story and technical design r1. Approved the complete proposed UX repair scope and acceptance. Routine implementation and scoped checks proceed; no approval of unrelated work inferred.


## As-built implementation

Shared CSS keeps one main vertical scroller and removes forced split lanes/table
max-height. On-demand native dialogs provide keyboard focus/close behavior without
style-writing UI libraries. Local SVG paths inherit semantic theme classes. Error
feedback keeps the operation and exact diagnostic accessible; discovery text is
not reused to claim that failed activation made no changes.

Configure uses a bounded searchable selector. Business sends exact source/entity/
status and optional dataset-scope filters to the Rust presentation reader. The
original bounded EvidenceRead still supplies chain identity and scanned-through
progress; React automatically requests the next empty window at the captured poll
interval and can pause. Resources explicitly request BusinessObservation records,
so PLC telemetry is not presented as business resources. Request history filters
business audit/execution types on the actual write chain. Missing target/source
fields are not inferred from unrelated records. A full correlated command timeline
and mutations remain the parent command workflow, not a claim of this repair.

Generic JSON business fields are rendered as bounded structured path/value previews
in the existing evidence adapter. Technical payload/hash fields are secondary.
Existing adapter-specific curated labels are preserved; no new vendor identity
switch is added. Payload preview traversal reuses the captured inspection page and
field-length budgets and retains the original evidence unchanged.

Ontology has a typed web-local Graph/Node/Edge read projection from validated
terms and effective rules. No parsing of human reference strings. Configured input
is bounded and validated strictly before graph construction; invalid data refuses
the graph. The existing page budget bounds matching terms, nodes and edges. The
central graph geometry asset limits visible neighbour rows for readable labels;
Previous/Next neighbours navigates those visual pages, with search for definitions
outside the bounded server neighbourhood. SVG coordinates/viewBox are structural
geometry; paint, stroke and typography remain central SCSS tokens. No new runtime
settings store or graph dependency. The original formatted reference API remains
available to its existing callers.

Relevant backend tests use defined graph origin/direction, unknown-focus refusal,
exact connection matching and two-source original WAL records with colliding IDs.
A marked disposable fixture includes 600 interleaved telemetry records before two
business records plus request audit history. This proves sparse-reader/display
behavior without adding a production fixture command or changing a real endpoint.
Mermaid structure/link consistency checked; rendered Mermaid not inspected.


Final usability details: draft actions are always near catalogue selection; meaning
and reviewed-apply forms are on-demand dialogs, so bounded data pages do not hide
actions at the bottom. Alert severity is textual/icon/semantic color and its count
is the single controlled action failure, not a fabricated global total. Readable
graph route grouping preserves every original relation and origin in the alternate
relationship view; no semantic merge is written back. Actual browser evidence and
qualification limits are linked criterion-by-criterion in the story.
