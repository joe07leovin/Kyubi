# DESIGN-011 r1 — Configure workflow stabilisation

Status: Approved r1; as-built bounded repair verified.
Story: [011](../stories/2026-11-09-011-configure-workflow-stabilisation.md).
Parent: [002 complete architecture/acceptance](2026-11-09-002-web-operator-workspace.md).
Baseline: main bd3d91f, 2026-11-09. Preserve existing local work and runtime data.

## Problem and evidence

The paired browser exposes a saved retained catalogue but does not make the next
action clear. Source inspection establishes a functional mismatch: Configure
stores `source` and uses it for discovery; catalogue reads contain only query,
offset and revision. A selected connection does not scope that list. The picker
also supplies no status because it receives only IDs. Browser tree observation
establishes disabled discovery/save/review and collapsed Workspace information;
it does not establish the underlying lock owner or live collector state.

`web/src/pages/Setup.tsx` receives `{message, workspace}` from setup_confirm but
only forwards workspace, losing explicit completion/continuation feedback.
`web/src/pages/Configure.tsx` renders retained metadata and desired collect flags;
runtime evidence is separately available in `web/src/pages/Operate.tsx`.
Neither saved settings nor an enabled desired flag proves a running source.

Capture and pointer automation are unavailable in the observed Edge session.
No complete visual/interactive workflow or current successful connection is claimed.

## ADR conformance

| Decision read | Constraint | Application |
|---|---|---|
| [0001](../adr/0001-hexagonal-architecture.md) | Core ports inward; adapters own protocols; composition wires. | Reuse application query/setup/status boundaries; no React protocol client. |
| [0020](../adr/0020-connection-workspace.md) | Draft/save/review and exact source identity are distinct. | Scope by ID, retain edits and selection, preserve CAS and existing serializers. |
| [0023](../adr/0023-runtime-mapping-activation.md) | Stored desired revision differs from observed runtime activation. | Label separate states, keep stale/unknown evidence explicit. |
| [0036](../adr/0036-web-primary-operator-interface.md) | Rust-served React, six workspaces, shared authority, theme and no pipeline canvas. | Repair existing Configure and its Operate handoff; no new UI framework/service. |

No new ADR proposed: this repairs conformance with existing decisions. Arbitrary
company-schema import and installed-adapter completion remain parent dependencies.

## Proposed contracts and ownership

1. Bind catalogue scope to an exact optional connection ID at the existing Rust
   query boundary. Reuse current index's exact source predicate; verify its
   escaping/identity handling before choosing a typed argument versus query AST.
   Do not concatenate unescaped UI strings into search syntax. Text search and
   connection scope intersect. All connections has no source predicate.
2. Reset page on scope changes, include scope in read-generation identity and
   preserve explicit selected identities across pages/scopes. Show how many
   selected records fall outside current scope, separately from outside page.
3. Show actionable persistent blocking state above affected controls, retaining
   diagnostics in disclosure. Distinguish editor lock, invalid workspace and
   unselected connection. Do not infer a lock owner or dismiss failure as success.
4. Preserve setup_confirm's actual result and returned identity. If the existing
   response lacks a machine-readable saved ID, extend the existing setup result
   minimally rather than deriving it from prose or selecting the first connection.
   Offer discovery for that identity; never auto-discover, auto-trust or activate.
5. Show concise retained/draft/desired/observed distinctions and a clear Operate
   next action. Reuse status evidence only where fresh and identified. Absence is
   unknown, not down. Do not invent runtime control or claim collection has started.

```mermaid
flowchart TB
    subgraph UI["React: presentation and local intent"]
        PICK["Exact connection scope"] --> CATALOG["Bounded catalogue and explicit selection"]
        SETUP["Reviewed setup result"] --> PICK
        CATALOG --> REVIEW["Existing revision-bound review"]
        STATE["Retained / draft / desired / observed guidance"]
    end
    PICK --> API["Existing Rust query validation and index"]
    REVIEW --> APP["Existing application save/apply authority"]
    APP --> WAL["Existing durable revision and audit evidence"]
    STATUS["Existing runtime status read; may be stale or absent"] --> STATE
```

This is proposed repair wiring, not an execution pipeline. Adapter declarations
remain authoritative for protocol requirements. No browser-to-device access or
second writer. Diagram structure reviewed; rendered preview not inspected.

## UX, safety, configuration and alternatives

Keep the current central theme and compact layout. Add only semantic classes/tokens
where necessary; no inline styling, density redesign or new dependency. No new
operating settings/store: existing page, selection, query and refresh budgets apply.
Retain exact review, permissions, saved values, cancellation and active-state
preservation after refusal. No actual PLC/business writes in review.

Rejected: another global visual redesign (does not fix scope/state); auto-selecting
the first connection (hides intent); automatically starting the collector (new
lifecycle/safety scope); removing lock protection (risks existing edits); claiming
schema/adapter completion from this narrow repair (violates parent acceptance).

## Acceptance, verification and approval

Story AC01 maps to Configure/ConnectionPicker and existing Rust catalogue query;
AC02 to shared Message presentation and Configure prerequisites; AC03 to Setup
result/continuation; AC04 to Configure/Operate guidance; AC05 to query generation,
selection and review; AC06 is the original disposable browser workflow.

Smallest gate: focused affected Jest tests; focused Rust exact-source/cursor tests
only if changed; appropriate fmt/Clippy for changed Rust; actual browser keyboard,
readable populated/empty/error states and full connection-to-evidence recheck.
Protect existing state. No full workspace or ignored tests. No passing tests yet.

User approved the presented r1 on 2026-11-09 with “approved”. Development proceeds
within that scope under rules.md. Review cannot claim the full journey works
until AC06 has actual evidence; a blocked parent dependency remains visible.

## As-built

Configure passes an optional exact source to the existing catalogue operation.
Rust validates it and binds a case-sensitive SQL predicate independently from
parsed text. Missing/null/empty source retains global behavior. Scope resets
offset; existing aborted-request protection rejects late reads. Selection remains
explicit across scopes and review names its whole-workspace authority.

Message has an opt-in expanded state for blockers and saved outcomes; other
consumers retain compact defaults. Setup forwards the actual message and newly
added source ID. Serialized backend execution compares port connection IDs before
and after confirmation: exactly one added ID is returned; zero/multiple additions
return null, prompting explicit choice. No form-field-name or prose parsing.
The notification retains its saved identity independently of later selection.
The next action uses existing discovery and Operate; no runtime control is invented.

No new settings, formats, dependencies or ADR changes. Native global command and
companion/assets rebuilt. See the story's criterion-level evidence and gate results.
Real existing-simulator discovery-to-sealed-read flow passed. Fresh encrypted
onboarding was not requalified; saved-result/back/stale presentation additionally
passed a labelled simulated-adapter browser contract, not native-driver certification.
Diagram matches implemented wiring; structure checked, rendering not inspected.
