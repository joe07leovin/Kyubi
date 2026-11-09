# DESIGN-013 r1 — Start with connections, not internal machinery

Status: Approved r1 first-page scope implemented and verified; full onboarding remains open. Date: 2026-11-09.
Story: [013](../stories/2026-11-09-013-web-onboarding.md).
Parents: [web architecture](2026-11-09-002-web-operator-workspace.md),
[setup](2026-11-09-003-connection-setup.md),
[model](2026-11-09-008-context-model.md), [rules](../../rules.md).
Baseline main `fad5bba`; preserve all existing work and data.

## Desired operator experience

The extension analogy means finding and enabling a capability without knowing
its implementation language. It does not require a marketplace, IDE replica,
pipeline canvas or LLM-generated interface. Bauhaus hierarchy and Material
interaction remain the visual direction: readable typography, breathing room,
one primary action and progressive disclosure through the existing central theme.

First paired opening, no connections:

```text
Connect your first source
Choose an installed adapter to get started.

Search adapters

Installed
  Adapter name     What it connects / declared capabilities     Connect

Can't find your adapter?   Add an adapter
```

This sketch describes hierarchy, not fixed geometry/style values. Adapter names
come from declarations, not a new hardcoded OPC UA menu. Only installed working
implementations get Connect. Empty/failed registry has a useful explanation.
Settings are secondary navigation, not competing primary actions above setup.
Existing users see Connections, their connection list and Add connection; their
catalogue remains available when intentionally working with data.

Full target journey:

```mermaid
flowchart LR
    PICK["Choose installed adapter"] --> CONNECT["Enter requirements / test / explicit trust where needed"]
    CONNECT --> MODEL["Choose approved contextual schema"]
    MODEL --> DATA["Discover or declare / select data"]
    DATA --> REVIEW["Review exact collection and mapping"]
    REVIEW --> ACTIVE["Apply and inspect actual activation"]
    PICK --> ADD["Missing adapter: install compatible package"]
    ADD --> PICK
    MODEL --> IMPORT["Provision company schema in Model"]
    IMPORT --> MODEL
```

The schema and compatible-package installation nodes are **required but currently
unimplemented**, not operational flows supplied by this visual slice. Connection
test success is not trust approval, schema approval, collection or write permission.
The order allows testing connectivity without approving meaning; contextual
mapping cannot silently use an unapproved standard. Payload decoding schema stays
adapter-owned; company contextual schema is the separate Model choice.

## Current evidence and smallest first delivery

[Configure](../../web/src/pages/Configure.tsx) interleaves settings, setup, connection
picker, discovery, draft and catalogue. [Setup](../../web/src/pages/Setup.tsx) can
render registry declarations through existing APIs. [Model](../../web/src/pages/Model.tsx)
is a reference view and reports editing unavailable. Existing
[metadata](../../crates/kyubi-web/src/workspace.rs) reports companySchemaImport false.

r1 simplifies the first page and entry into the existing Setup flow. It is not
approval to implement package execution, external PLC lifecycle or a model store.
Add adapter opens an honest integration/help view explaining current support;
it must not pretend a library URL or declaration installs a driver. No unsupported
PLC4X install action or external executable upload is offered. Schema availability
and the Model location are visible; do not offer nonfunctional schema selectors.
Those backend gaps remain required parent work, and this slice cannot be described
as completed onboarding. This limit is presented before implementation, not at closure.

## Ownership, states and boundaries

Use existing registry data, WorkspaceIo actions and central design components.
Navigation distinguishes overview, adapter selection and active setup; independent
query/disclosure stays local. Do not apply the unapproved broad story-012 reducer
proposal by stealth. Existing test/review/generation guards remain intact. Back
keeps drafts; effects do not auto-discover/connect/start collection on render.
Status comes from available evidence, never from merely being configured.

```mermaid
flowchart TD
    UI["Web onboarding / connection overview"] --> REG["Existing Rust registry metadata"]
    UI --> SET["Existing declared Setup renderer"]
    SET --> APP["WorkspaceIo test / review / explicit save"]
    APP --> OWN["Existing adapter / security / revision owners"]
    UI --> INFO["Honest unavailable-feature guidance"]
```

No new backend authority, store, dependency, protocol rule, operating-system
assumption or tunable. Search/selection reuse existing configured budgets. Theme
owns concrete SCSS values, including weight/line height/spacing. No inline styles.
Loading, unavailable registry, no match, failure, read-only and success/next-action
states are mandatory; keep technical diagnostics behind accessible details.

## ADR conformance and alternatives

| Decision | Application |
|---|---|
| [0001](../adr/0001-hexagonal-architecture.md) | React presents registry/actions; no drivers, policy or persistence in the page. |
| [0020](../adr/0020-connection-workspace.md) | Discovery, selection, meaning, desired save and activation remain distinct; preserve drafts, exact keys and revision checks. |
| [0031](../adr/0031-shared-certificate-preparation.md) | Reuse explicit material review and protocol profiles; onboarding cannot auto-trust. |
| [0033](../adr/0033-local-runtime-policy.md) | Existing captured settings/authority retained; no new fallback values or store. |
| [0036](../adr/0036-web-primary-operator-interface.md) | Web primary, no TUI work, retained CLI/data, six named workspaces and central theme. |

No ADR change needed for presentation/navigation. Schema persistence and external
adapter lifecycle need concrete separate designs before their dependent code.
Reject another framework: existing React/components suffice. Reject static cards
claiming unsupported integrations work. Reject hiding technical debt behind a
chatbot or making users manage the runtime merely to connect a source.

## Acceptance and verification

ON01–ON03: first-page/empty/existing-workspace scenarios and actual registry-backed
browser. ON04: existing Setup/settings tests plus disposable setup/back/review/save
flow. ON05: honest schema availability, not proof of import. ON06: focused keyboard,
layout, loading/error and central-style checks at representative desktop/narrow widths.
Use delayed-response/read-only/empty fixtures where backend capabilities differ;
label fixtures. One native bundled browser check, no workspace test sweep.

Compatibility: no schema/WAL/config migrations, file/CLI callers unchanged,
user settings and retained state preserved. No device/business writes or new trust.
Recovery uses existing application behavior; closing a page is not cancellation
of an admitted action. No zero-regression, capacity or regulatory guarantee.

## Approval / as-built record

r1 presented for discussion; user answered “ok continue” to the explicit r1
approval question on 2026-11-09. Approval covers the first-page simplification,
not story 012 or adapter package/schema backends. Existing catalogue/form state
stays mounted across local overview navigation; visible lists use page_records.
Source and local links/diagram structure checked; rendered Mermaid not inspected.
The complete parent installation/schema/operator acceptance remains open.

### As built

`AdapterPicker.tsx` renders/searches/pages existing registry declarations and
explains missing-adapter installation limits through a keyboard-accessible dialog.
`ConnectionOverview.tsx` renders/searches/pages existing connections. Both use
the captured page_records policy; pagination arithmetic and UI state tags are
structural, not new deployment policy. Fixture implementations prove rendering
variation only, not installed external-driver qualification.

Configure starts the picker for no connections, otherwise the overview. Catalogue
state remains mounted behind explicit Browse data/Back navigation, preserving
selection and meaning edits. Settings move into a secondary disclosure. Setup
retains exact actions, target contexts and reviews; choosing the same adapter
preserves typed values and focuses the first editable field. Review hides the
input wall until Keep editing; no server checks are replaced by UI state.

Existing SCSS tokens supply all new layout/type values. No new dependency,
Rust production source, application contract, storage format, trust, authority or
driver behavior changed. Native executables were rebuilt for bundled asset proof.
Story 012 remains unapproved/unmodified. No new TUI work.

Focused gate: 22 tests across onboarding/configure/settings-port, TypeScript,
style guard, assets and native binary build; fmt passed. Backend Clippy/tests
are N/A for this frontend-only source change, rather than another broad gate.
Browser harness proves actual Rust test/review/save/discovery/draft recovery with
disposable state and independent CLI readback. The saved change is desired
configuration; live activation/collection is not claimed by this slice.
Desktop/narrow screenshots inspected; diagram rendering remains unverified.
