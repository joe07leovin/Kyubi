# DESIGN-013 r1 — Start with connections, not internal machinery

> Withdrawn as active web implementation work, 2026-11-09, by explicit owner
> request to delete web. Historical scope, approvals and evidence below are
> retained. Follow [ADR 0038](../adr/0038-web-removal-and-driver-priority.md)
> and story/design 014; missing adapter/model capabilities remain unfinished.


Status: r1 delivered as dc5ef48; r2 approved, implementation in progress. Date: 2026-11-09.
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

## r2 — Functional onboarding and an aligned adapter browser

This section replaces the implementation scope for future work, not the historical
r1 evidence. User rejected r1's usable-only-native-card/help-only installation and
schema paths. Full acceptance is FULL01–FULL09 in the linked story. Backend gaps
are work to implement, not text to put behind Add/Choose buttons. Proposed
[ADR 0037](../adr/0037-installed-adapters-and-context-models.md) records the material
changes to installed execution, model authority and legacy interpretation.

### Actual boundaries that must change

- [adapter_settings::registered](../../crates/kyubi-bin/src/adapter_settings.rs)
  registers one concrete setup implementation. Its existing validated
  [DeclarationRegistry](../../crates/kyubi-config/src/setup.rs) is metadata, not
  installation/execution authority.
- [SourceFactory::build](../../crates/kyubi-bin/src/run.rs) accepts OpcUaDevice
  and constructs native workers explicitly. [Source](../../crates/kyubi-core/src/ports.rs)
  is already read-only, stream-based and neutral; preserve that port and its
  shutdown/backpressure contract. Generalize factory inputs behind application
  ownership, rather than adding a second vendor switch in web/composition.
- [plugin v1](../../crates/kyubi-ingest-json/src/plugin.rs) describes business
  read plans/page decoding, not an external PLC session. Preserve it. A new
  separately negotiated source-process contract must reach real Source events.
- [Standards::default and MappingSchema](../../crates/kyubi-core/src/mapping_schema.rs)
  and [Isa95Path](../../crates/kyubi-core/src/mapping.rs) impose legacy context.
  Extra CSV cells already survive, but they alone are not typed company models
  or a working non-ISA publication path.
- [Protocol](../../crates/kyubi-core/src/channel.rs) has frozen identity codes;
  [business observations](../../crates/kyubi-core/src/business.rs) have their own
  identity/delivery semantics. Do not encode CRM records as fake sensor channels.
- The r1 `.onboarding` class caps the entire browser at form-max. Replace that
  constraint for browsing; retain readable form width only while entering details.

### Operator layout and flow

Keep the six application workspaces. Inside Configure the adapter browser has a
secondary navigation rail with **Connections**, **Installed**, **Available** and
**Import package**. The main pane uses the remaining width, with one aligned
toolbar (title/search/filter), compact adapter rows or a responsive grid, and
selected-adapter details in a deliberate pane/drawer. Details appear on selection;
do not reserve an empty inspector lane. Actions align consistently to the row/grid.
Installed versus Available is installation state, not a hardcoded protocol category.

```text
Configure
  Connections      Adapters              Search adapters              Filter
  Installed        Name / publisher      Capabilities     Version     Action
  Available        … actual catalog entries, aligned to the same grid …
  Import package

Selected adapter: details / requirements / install review
```

Selecting Connect opens **Connection → Model → Data → Review → Collecting**.
Only the current step is expanded; Back retains typed input. Trust preparation
is an adapter-declared substep of Connection. Model is a real explicit choice,
not a collapsed FAQ. Unsupported discovery offers a labelled address/resource
entry/import action. Show existing schemas and supplied profiles with required
fields/impact preview before approval. Provide source-original/raw-only collection
as an explicit operator choice; it is not an approved contextual mapping.

Typography, grid, rail, gaps, density, row/card dimensions, form width and responsive
breakpoints come from named central theme tokens. No inline styles or JavaScript
layout mutation. Browsing and editing intentionally use different width rules.
Validate wide, medium and narrow layouts with multiple adapter/connection counts;
no count becomes a fixed product capacity. Keep Installed/Available actions useful
offline; no arbitrary external project is described as installable without a package.

### Installed packages: an actual usable boundary

Add a runtime-neutral application registry/ports consumed by both setup and Source
construction. Native OPC UA is a built-in registration with its existing identity;
external implementations use the same configuration/resource/action descriptors.
Registration is generic infrastructure; the composition root supplies the built-in
implementations and connects ports, not protocol-selection business logic.

Concrete proposed ownership: `kyubi-integration` is a neutral application crate
depending on core and application error types only, owning registry/onboarding
state transitions over PackageRepository, adapter factory and model-revision ports.
Core holds serializable identity/capability/model contracts. `kyubi-config` implements
managed registry and immutable-bundle persistence without depending on WAL or driver
adapters. Source adapters implement factories over their native SDK or process host.
Extract existing generic child-process I/O/admission/reap plumbing into a small
`kyubi-process` infrastructure utility only when both the preserved business host
and new source host consume and verify it. Those two crates are explicit proposed
dependency additions, not new deployed services. Architecture tests retain exact
allowances; no adapter imports a peer adapter to reuse its process engine.

A versioned package manifest carries independent implementation ID/version,
publisher/provenance, package file hashes, compatible host/process contract,
platform/runtime prerequisites, entry point, declared fields/capabilities/resource
kinds and read-only permissions. Protocol identity is separate from implementation
identity. Install means validate/review, stage files under the managed package root,
verify their exact hashes and prerequisites, atomically register, then expose Connect.
It does not launch device access or grant writes. Reject conflicting ID/version
content, path traversal/links, unsupported contracts/platforms and executable paths
escaping the installed root. No shell command strings, postinstall scripts or
ambient credential inheritance. Hashes prove integrity, not publisher authenticity:
the catalog/package source and explicit code-install trust must be clear.

Available comes from a versioned configured package catalog and local package import.
Ship real Kyubi-built packages for the initial supported integrations. Install from
bundled/local artifacts works offline. Configured remote catalog artifacts require
HTTPS and approved publisher/source; upload/download/extract runs on bounded workers,
with streamed byte budgets and staged cleanup. No live package executes merely to
populate Available. Package activation pins exact version/digest; installing an
update cannot hot-replace running connections. Prevent removal of referenced versions.
Existing package/config snapshots remain selected if install/update fails.

The first real external package is a Java PLC4X bridge, covering OPC UA as a second
implementation and Modbus as a materially different protocol. Pin PLC4J **0.13.1**
for this bridge proposal, with explicit driver artifacts and dependency/license
inventory. It is a deliberate baseline, not a claim of latest release. Java/runtime
requirements are package prerequisites, not a mandatory dependency for native Kyubi.
Keep artifacts out of Git history; build release packages with checksums.

Official versioned documentation establishes the Java API + driver dependency and
capability checks: [PLC4J](https://plc4x.apache.org/plc4x/0.13.1/users/getting-started/plc4j.html),
[OPC UA](https://plc4x.apache.org/plc4x/0.13.1/users/protocols/opcua.html),
[Modbus](https://plc4x.apache.org/plc4x/0.13.1/users/protocols/modbus.html).
The newer [driver-metadata API](https://plc4x.apache.org/plc4x/pre-release/users/driver-metadata.html)
is documented under pre-release; do not assume it exists in 0.13.1. The bridge's
versioned package declares audited configuration metadata and checks actual
connection capabilities. Do not expose insecure PLC4X defaults silently: security
and certificate actions retain profile-specific validation and explicit review.
No dependency/runtime download is performed during design preparation.

### Source-process lifecycle and business consumer

The proposed source-v1 exchange is distinct from business plugin v1. It uses
bounded, correlated frames over process stdin/stdout, with **describe, open, browse,
read, close** operations; read is a bounded pull, not an unbounded push stream.
Open reports verified capabilities/session status. Browse may explicitly return
unsupported. Read returns readings/status/gaps with canonical address, payload
encoding, exact payload, source quality/time if available and correlation identity.
Host supplies run/receive time and validates every identity, size and selected-channel
binding. Unsupported/malformed payloads fail visibly, never become invented values.
Per-driver conversion from PLC4J values stays in the bridge; shared code contains
no protocol-name conditional. Only declared drivers verified in the package show Connect.

Rust owns process admission, bounded requests, cancellation/reaping, restart
coordination, captured polling/backoff, WAL handoff and audit. The adapter owns
protocol session/driver behavior. Reuse supervision/process/security mechanisms
where contracts fit, extracting transport-neutral process plumbing only when both
business and source consumers demonstrate it. Do not implement another WAL or
generic retry engine in Java. Never call a write API through source-v1.
Canonical OPC UA/Modbus channel IDs retain existing codes/address semantics;
implementation replacement is not a new channel identity. External worker origin
also binds the package/config so existing command readback cannot silently treat an
unqualified replacement as its previously approved native source. Preserve native
origin formulas; gateways fail closed until the new origin profile is qualified.

For future protocols absent from Protocol's frozen codes, propose the generic
external namespace extension in ADR0037. Existing records/IDs stay byte-identical.
Unknown protocol metadata is never relabelled OPC UA to fit the host. New plugin
languages implement the same process contract, not a Rust trait-only interface.

The business onboarding consumer is generic HTTP JSON over existing Rust HTTP,
mapping, traversal, outbox and durable ingress ports. Its package declares resource,
read-plan/identity/revision/pagination capabilities; vendor plugins keep their rules.
Input/output field mappings use reviewed bounded path selections, not executable
scripts. Preserve original business bytes/receipts/checkpoints and source scope.
Prove setup against a disposable non-openMAINT API; do not claim that any API works
by changing only its URL. Existing openMAINT/Python compatibility stays usable.

### Company-model provision, selection and actual consumers

Create a pure typed ContextModel contract with stable model/entity/field IDs,
labels, primitive/object/list types, nullable/required/cardinality constraints,
units and explicit relationship targets. Model candidates are non-executable.
First import format is an explicitly supported **JSON Schema 2020-12 subset**:
properties, required, primitive types/null, arrays/items, enums, local $defs/$ref,
numeric/string/list bounds, titles/descriptions and documented Kyubi ID/unit/
relationship annotations. Reject unsupported keywords, remote refs, forbidden
cycles and lossy conversions before approval; never silently drop constraints.
Non-JSON formats need an importer and are not advertised as already supported.
For missing stable IDs, propose path-based IDs visibly; later renames require
explicit identity reconciliation instead of silently creating new meaning.

Persist normalized model candidates and original imported bytes in **existing
immutable revision bundles**, behind an application model repository port.
Use the existing staged marker, exact-byte review, hash/audit and CAS action;
do not add an independent configuration database. A bundle may contain a versioned
model snapshot/catalog and connection bindings. Only the bundle reference is
authoritative. Current CSV/collection authorities remain readable; new optional
components are included in a domain-separated revision digest. New readers retain
the frozen old digest interpretation; prior bytes/hashes are not reserialized.
Corrupt/missing referenced models fail visibly and keep the prior active snapshot.

Explicit model approval and connection selection are separate: approve the model
revision in Model/import review; bind that exact revision in the connection's
reviewed configuration. Supplied ISA profiles are versioned selectable models,
not silent defaults for fresh setup. Legacy workspaces retain their historical
ISA interpretation, visibly labelled legacy—not fabricated operator approval.
Changing required fields/types/relationships displays impact on existing bindings;
no implicit remapping or active semantic migration.

Configure receives dynamic fields/validation from that model. Reuse preserved
extra cells where lossless; introduce a ContextBinding/projection for arbitrary
fields instead of coercing company fields into site/area/unit or Isa95Path.
The same model validator is consumed by business resource mapping. Model and
Ontology expose stable revision-bound references; importing a schema does not
assert inferred knowledge or approve ontology terms. Preserve original evidence.

Kokonoe JSON/Parquet context projection must carry the selected model revision and
typed bindings. Existing ISA topic/payload profiles remain compatible. Generic
context publication needs its own declared route/profile using stable source/model
references; no fake ISA levels and no schema permission to execute commands. Raw
WAL identity/bytes stay unchanged. A custom schema stored but unused by mapping or
egress does not satisfy FULL05. Unsupported Sparkplug type/profile mappings must
be explicit; existing faces continue without reinterpretation.

### Review, collection control and recovery

Use one correlated onboarding draft/review with adapter version/digest, endpoint/
secret refs, model revision, selected resources, mapping and existing base revisions.
Every input change invalidates dependent reviews. Jobs expose typed stage, next
action, current identity/generation and a bounded retained result; transport timeout
does not mean no effect. Resume/reconcile admitted work rather than blindly retrying
install/commit/start. No broad story-012 refactor is authorized by this focused need.

Start collection is an actual Rust application action through an injected local
CollectorControl port. Reuse `run`, WAL locks, source supervisor and audited handover;
do not run protocol code in HTTP handlers or treat a cache as process ownership.
The local controller must detect an existing collector, support managed graceful
stop, preserve collection when the browser closes, and avoid launching a competing
writer. If control belongs to an external service manager, expose that ownership
and observed status rather than falsely claiming this browser started it. Local
managed mode is required for the disposable full-onboarding acceptance; installing
system services or changing OS startup is outside this proposal.

Completion requires fresh source/session evidence, active revision and actual WAL
head/readings; idle but healthy sources remain distinct from stale status. Failure
keeps prior desired/active evidence clear. Uninstall/rollback never deletes WAL,
model history, pending outboxes or credentials. No live PLC/business command writes
are introduced by onboarding or by a package capability advertisement.

```mermaid
flowchart TD
    WEB["Web: adapter browser + guided connection/model/data review"] --> APP["Rust onboarding application + exact job/revision guards"]
    FILE["CLI / settings and schema files"] --> APP
    APP --> REG["Installed package registry / validation and explicit install trust"]
    REG --> NATIVE["Registered native Source / business implementations"]
    REG --> PROCESS["Bounded source-v1 / business-v1 process hosts"]
    PROCESS --> JAVA["Installed Java PLC4X bridge: protocol rules"]
    APP --> MODEL["Pure ContextModel validation / mapping projection"]
    MODEL --> BUNDLE["Existing immutable bundles / CAS / audit"]
    APP --> CONTROL["CollectorControl: existing run / supervision ownership"]
    NATIVE --> CONTROL
    JAVA --> CONTROL
    CONTROL --> WAL["Existing sole raw WAL writer"]
    WAL --> EGRESS["Kokonoe / context projection / independent evidence reads"]
    BUNDLE --> CONTROL
    BUNDLE --> EGRESS
```

The browser never owns device connections, approvals, WAL or the model authority.
Packages are trusted code installed explicitly, not an OS sandbox. Existing
business read process exchange remains separate and backward compatible.
Diagram structure checked; rendered Mermaid not inspected.

### ADR fit and material decisions presented for approval

| Decision | r2 conformance / proposed change |
|---|---|
| 0001/0011/0034 | Preserve inward ports and leaf utility rules. New neutral application lifecycle ownership avoids moving generic orchestration into composition. Dependency allowances must be exact in architecture tests. |
| 0002/0003 | Preserve all old record codes/IDs/bytes; new generic external identity is additive with independent vectors and refusal by unsupported readers. |
| 0009/0020 | Legacy ISA/CSV/combined revisions preserved. Add explicit ContextModel/binding semantics and generic collection entries; no hidden legacy-default behavior for fresh onboarding. |
| 0023/0024 | Extend existing candidate digest/readiness/activation/rollback to pinned package/model/generic sources; sealed ordering and prior-active recovery retained. |
| 0022/0030 | No write permission in Source or model/package setup; business evidence/identity remains distinct and governed execution unchanged. |
| 0029/0032 | Rust retains common business lifecycle/HTTP/outbox and checkpoint ownership; vendor plugins remain narrow. Preserve pending Python/native recovery files. |
| 0031/0033 | Reuse security profiles and captured configuration; declare every new package/process/model budget in existing policy authority and file/web paths. |
| 0036 | Retain web/CLI boundaries, six workspaces, no pipeline canvas or TUI duplication; use central typography/spacing and actual browser evidence. |

Approve ADR0037 as the narrow extension of these decisions, not blanket replacement
of previous guarantees. Alternatives rejected: cosmetic-only card changes, a static
list of driver names, a Node/marketplace service, UI-owned schema state, another
retry/journal engine, arbitrary scripts and moving all lifecycle logic into Java.

### Settings and execution order

Reuse existing policy fields when their documented purpose matches. Add owned
`adapters` and `models` budget groups only where required: package/catalog byte
and file/expanded-size limits, installed disk quota, concurrent install jobs,
process frame/request/response limits and close/reap deadlines, schema byte/node/
depth/ref limits and model/history capacity. Defaults belong in versioned assets;
units/ranges/relationships, authority, secret handling and activation are shown in
settings file and web before use. No production literal supplies a hidden budget.
Package prerequisite sizes and measured test artifacts inform the default assets;
capacity claims require evidence, not this design. Registry/model paths are
workspace-owned settings and support explicitly chosen local storage locations.
Historical numeric policy decoding remains frozen; no corrupt-store fallback.

Implement the full chain in the story's order. Each coherent change gets its
focused tests, affected all-target Clippy/fmt and normal action evidence. Schema/
identity changes add relevant compatibility readers/vectors, not a full workspace
run. Required final rehearsal: native OPC UA + installed Java OPC UA + Modbus,
and non-openMAINT HTTP JSON; new and established workspace; non-ISA model file/web
review and actual published context; stale/corrupt/cancel/duplicate/rollback;
collector restart, sealed WAL verify and independent readback. Mock UI/trait
fixtures are supporting evidence only. Platform/hardware/soak qualifications are
named separately; no automatic GMP/CFR claim.

### r2 discussion record

Approval: Joe Leovin, 2026-11-09, “ok proceed”, in direct response to the explicit
r2 + ADR0037 approval question. Approves the complete presented r2/ADR scope;
no repeated approval is needed for routine implementation steps. Historical
preparation text below records the state before that approval.

Historical preparation baseline: dc5ef48. At presentation no r2 implementation
had been performed. The explicit approval recorded above supersedes that waiting
state; it does not establish implementation or operator acceptance.

### r2 as-built progress — package storage (implementation in progress)

`kyubi-core::adapter` declares read-only package metadata and the storage port.
`kyubi-config::packages::DirectoryPackages` admits host-local directory packages,
streams inventory verification/copy with an injected buffer, stages private immutable
objects and publishes a leased, atomic TOML registry. Review binds manifest bytes,
source and registry revision. Unknown declarations, hash/length changes, conflicting
versions, stale reviews, links, busy leases and exhausted storage fail visibly.
Orphan staging contributes to disk/entry budgets and is preserved for recovery.
No install executes code or grants source/certificate/write permission.

The settings group is named `packages` (rather than the proposed broader
`adapters`): it owns only installation limits. Current settings documents are v7;
v1–v6 keep original values/bytes and receive the frozen v6 package-policy extension.
The existing numeric editor/file authority supplies validation and CAS. Limits are
non-secret, captured when opening package management, and reopening management
activates a changed snapshot. Store location remains caller-supplied absolute input;
the web composition inherits its absolute package root from the operator-selected
workspace state directory, using the fixed `adapter-packages` managed namespace.
Defaults in host-defaults.toml
are provisional admission choices, not qualified PLC4X capacity measurements.

| Setting | Unit / range / owning consumer |
|---|---|
| packages.document_bytes | Nonzero bytes; at most package_bytes and admission.max_capacity; manifest/registry reader |
| packages.package_bytes | Nonzero bytes; at most installed_bytes; exact manifest plus artifacts |
| packages.files | Nonzero files; at most scan_entries and admission.max_capacity; manifest inventory |
| packages.installed_bytes | Nonzero bytes; at most admission.max_database_bytes; managed artifact quota including staging |
| packages.versions | Nonzero versions; at most admission.max_capacity; registry admission |
| packages.copy_chunk_bytes | Nonzero bytes; at most package_bytes and admission.max_capacity; streaming working buffer |
| packages.scan_entries | Nonzero entries; at least files and at most admission.max_capacity; bounded quota traversal |

```mermaid
flowchart LR
    INPUT["Caller-selected package directory"] --> REVIEW["Bounded manifest and streamed hashes"]
    REVIEW --> TOKEN["Exact candidate + registry review digest"]
    TOKEN --> TRUST["Integration application: explicit code trust"]
    TRUST --> STORE["Config infrastructure: recheck under lease"]
    STORE --> STAGE["Private staged object / quota admission"]
    STAGE --> POINTER["Immutable object + atomic registry"]
    POINTER --> HOST["Execution host — unfinished; install executes nothing"]
```

This diagram describes implemented storage and labelled missing execution-host
wiring. Structure/source consistency checked; rendered preview not inspected.
Native executable permissions, available catalogs, runtime prerequisites, actual
process hosting, package audit integration, final web verification, model import and
the complete FULL01–FULL09 rehearsal remain unfinished. No supporting test is
substituted for those operator outcomes.

`kyubi-integration::PackageManager` now owns one explicit review session, cancellation
and idempotent install delivery over the core repository port. It depends only on
core. The existing serialized web management worker delegates package list/review/
install/cancel actions to it; read-only workspace ownership blocks mutations.
Composition injects DirectoryPackages with the captured settings snapshot. The
browser shows streamed-operation loading/failure states, exact identity/publisher/
hash/capabilities/runtime requirements and separate code-trust consent. A changed
source invalidates the review; no external Connect action is advertised before the
source host exists. Installed native implementations retain their existing setup.
The browsing grid uses the available width; its geometry is owned by the central
theme. Import forms retain a separate reading width. Native browser verification
and remaining FULL01–FULL09 evidence are tracked in the story, not presumed here.

### r2 as-built progress — source-process boundary (unfinished collector integration)

The source-v1 DTOs now live in core/adapter_source.rs. Frames are bounded UTF-8
JSON plus LF, with typed operations/results, exact bytes and explicit namespace/
frozen-code metadata. Shared code translates representation codes; it never chooses
a driver by a protocol/vendor name. External code 4 uses the accepted canonical
namespace/address envelope. Storage decoding rejects malformed external envelopes;
existing code 1/2/3 identities and known answers remain unchanged. Installed-origin
hashes bind protocol, endpoint, package and configuration independently of channel ID.

kyubi-process extracts existing child environment/admission/reaping and bounded
serialization. Business-v1 retains its public ProcessSpec path by re-export and
its one-shot framing/deadline behavior. The second actual consumer,
kyubi-source-process, owns a long-lived typed Session with Starting/Ready/Open/
Closed/Failed states. It checks the running identity/capabilities before settings,
selected channel/encoding, reply correlation/version, frame/value/payload/cursor
bounds and explicit close. Moving the owned pipes/child into each exchange means
cancellation immediately drops/terminates that child; its slot remains held until
reaping. Repeated accepted channel updates remain separate observations.

```mermaid
stateDiagram-v2
    [*] --> Starting: shared child admission
    Starting --> Ready: verified describe
    Ready --> Open: reviewed settings / exact selection
    Open --> Open: bounded browse or read
    Ready --> Closed: confirmed close / observed exit
    Open --> Closed: confirmed close / observed exit
    Starting --> Failed: malformed / rejected / timed out / cancelled
    Ready --> Failed: malformed / rejected / timed out / cancelled
    Open --> Failed: malformed / rejected / timed out / cancelled
    Failed --> [*]: shared kill / reap / release admission
    Closed --> [*]: release admission
```

This describes the implemented library boundary, not a registered collector or
working PLC4X driver. Diagram structure/source consistency checked; rendered
preview unverified. Source Limits are explicit captured inputs with no defaults;
the settings-file/web binding, source factory/reconnect/WAL integration, Java package
and operator setup path remain unfinished and block FULL02/FULL03/FULL06/FULL09.
The fixture process proves lifecycle/bytes and isolation only, with no network,
PLC/business write, production certificate grant or OS-sandbox claim.

### Approved compact navigation implementation

Approval: user “ok start”, 2026-11-09, after the screenshot-led compact rail /
contextual-panel discussion. This implements r2 presentation under ADR0036; no
ADR change or driver/policy migration. Reuse the existing SVG icon system and
central SCSS theme. Extract navigation presentation into one component; keep route
and Configure/form state in App so rail toggling cannot remount a form. Expansion
is transient view state, not a new operational setting or storage authority.
Default is the slim rail; expanding reveals names. Existing Configure lists are
contextual content, not an additional permanent empty pane. Six workspaces and
keyboard shortcuts remain. Tooltips/accessible names work without icon fonts.
New geometry tokens belong solely to _theme.scss; no style props or JS layout.

```mermaid
flowchart LR
    RAIL["Compact global rail / expand control"] --> ROUTE["Existing App route state"]
    ROUTE --> CONTEXT["Existing selected workspace / connection context"]
    CONTEXT --> FORM["Retained Configure draft / form"]
    THEME["Central theme geometry and typography"] --> RAIL
```

NAV01–NAV03 evidence is recorded in the story. This change does not implement or
claim Available catalog, PLC4X collection, company-schema import or FULL closure.
Diagram/source consistency and rendering qualification are recorded at delivery.

As built: Navigation owns only transient expansion. App retains route and Configure
state. Compact adapter entries reuse existing Connect/import handlers; toolbar and
mobile row geometry use central theme tokens. Native verification/screenshot paths
and NAV evidence are in the story. Diagram structure matches code; rendered Mermaid
not inspected. No claim of finished external-driver onboarding follows this UX fix.

### Correct browsing density across the three rejected routes

Within the approved r2 reference-led layout, apply one bounded onboarding shell to
connection overview and setup; data catalogues retain their existing wider shell.
Use one browse-entry presentation for native/installed adapters and connections,
with theme-owned row geometry and a bounded two-column browsing grid. Limit package
forms separately and stop flex actions stretching. Reuse all existing actions,
query limits, revisions and approval controls. No ADR change from ADR0036:
presentation only, static central theme per the user's explicit allowance.

```mermaid
flowchart LR
    THEME["Central browsing/form tokens"] --> SHELL["Bounded onboarding shell"]
    SHELL --> CONNECTION["Compact connection entries / existing browse action"]
    SHELL --> ADAPTER["Compact adapter entries / existing connect action"]
    SHELL --> IMPORT["Compact package form / existing trust review"]
    CONNECTION --> DATA["Existing wider signal catalogue"]
```

These are density corrections to the previously approved UI, not a new backend
scope or a claim that the unfinished FULL contract is complete. Evidence is tracked
as DENSE01–DENSE03 in the existing story; no additional tracker. Diagram structure
will be checked against source; rendered preview qualification recorded at delivery.

As built: ConnectionOverview and AdapterPicker share browse-entry styling;
Configure applies the bounded shell only outside the signal catalogue; Setup
uses the same shell. The theme owns width, typography, control height and package
form grid tokens. Package actions retain existing trust/consent handlers.
DENSE01–DENSE03 native screenshot and scoped verification evidence is linked in
the story. Diagram/source structure checked; Mermaid rendering unverified.
