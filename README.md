# Kyubi

The primary operator interface is the bundled React/TypeScript web app.
The first native review copy provides Configure, Operate, Inspect, Business,
Model and Ontology through existing Rust ports. Run it from this checkout:

```powershell
kyubi web
```

The command opens your default browser. Enter its one-use pairing code from the terminal.
For a headless session, use `kyubi web --no-browser` and open the printed URL yourself.
Keep codes private. A running TUI retains its draft lease: web then opens read-only;
close the other editor normally and restart web to edit. The installed executable must be rebuilt for this command; close any running TUI
normally before upgrading it. The companion executable remains available for developers.
See [web setup, development and limits](web/README.md). This is a review build,
not completion of all setup, business-action or context-editing workflows.
CLI supports administration, automation and recovery. Existing TUI behavior remains
available, but new TUI feature development is frozen; new operator flows are ported
to web over the existing Rust services, without building a second interface.
Configure starts with installed adapters in an empty workspace, or your searchable
connection list in an existing workspace. Navigation starts as a compact icon rail;
use its top button to expand workspace names. Keyboard labels/tooltips and the six
workspaces remain available in either mode. Adapter browsing uses compact aligned
entries with search and import actions in the toolbar. Choose **Browse data** to discover or
manage a connection's catalogue; returning to connections preserves draft edits
and selection. **Import package** reviews and registers exact local package files
after explicit code-trust consent. Registration does not activate a driver:
external connection hosting and company-schema import/selection remain unfinished.
Use **Connection settings** inside the data view, **Settings → Operational settings**
for component/runtime policy, and **Read settings** inside signal details.
**Settings → Interface settings** controls web presentation separately.
Testing, review, saving and observed activation remain distinct.
The [web usability repair](docs/stories/2026-11-09-010-web-usability-and-context.md) adds compact alerts, a single connection picker, Business filters/history and a directed Ontology view; wider child workflows remain open.

Kyubi provides **traceable operational context across plant and business systems,
with governed two-way execution**. It seals observations into a local append-only
write-ahead log (WAL), connects them to reviewed meaning and evidence, and supports
separately approved actions with independent readback. Ingress and egress remain
protocol-, vendor- and language-neutral boundaries.

**Context as a Service** describes the product offering: observations enriched by
asset/process models, ontology, documents and business feedback, available to
operators and connected applications. It does not require cloud hosting. Two-way
communication and model-based context help are committed product scope, alongside
document enrichment and feedback from business actions. Their full workflows are
still being built; the capability table below states what works today.

- **Kyubi** is the collector and local execution runtime. It owns source adapters,
  the local WAL and audited execution. It can run on a floor, at a site, or in a
  cloud network that can reach its sources.
- **Kokonoe** is the publishing layer. It projects sealed data into MQTT JSON and
  Sparkplug B. Existing `[weft]`, topic and module identifiers remain compatible.
- **Nexo** is the planned central hub for collector registration, site visibility,
  user access, configuration rollout and command oversight across sites.

A PLC, CMMS, CRM or ERP is a source-system category, not the platform boundary.
An adapter owns its protocol/vendor behavior; a connection is a configured
instance of that adapter. Native implementations use Rust ports. External plugins
can use a versioned process/wire contract; full installed-package, language-neutral
hosting remains unfinished. Merely changing a URL does not adapt a new business API.

## Context and the operational feedback loop

The **model** represents actual assets, processes, signals and relationships;
the **ontology** defines their meaning and relationship types. Manuals, SOPs and
service reports add revision-specific supporting context. Business feedback adds
findings, tickets, actions and observed outcomes. A ticket may concern an asset
without being triggered by a PLC reading; event-triggered tickets retain the exact
reading/rule references. Model-based help can use these relationships; any learned
classifier or model-generated suggestion remains distinct from approved context.

This diagram shows the **required product workflow**, not a claim that every node
is already implemented. Existing model/ontology views and sealed observations are
foundations; complete document/feedback linking, context help and business execution
remain delivery work.

```mermaid
flowchart LR
    OBS["Sealed observations / events"] --> MODEL["Model: actual assets and process relationships"]
    ONT["Ontology: types, meaning and relationship rules"] --> CTX["Reviewed operational context"]
    MODEL --> CTX
    DOC["Manuals / SOPs / reports: exact revisions and anchors"] --> CTX
    FEED["Business feedback: tickets, findings and outcomes"] --> CTX
    CTX --> HELP["Model-based context help / evidence-linked proposals"]
    HELP --> REVIEW["Human review: accepted / disputed / rejected"]
    REVIEW -->|"approved contextual relationships"| CTX
    CTX --> SERVE["Operator views / governed application egress"]
    CTX --> REQUEST["Proposed device or business action"]
    REQUEST --> POLICY["Policy / separate approval / sealed intent"]
    POLICY --> EXEC["Audited execution adapter"]
    EXEC --> READ["Independent normal-source readback"]
    READ -->|"confirmed outcome or visible uncertainty"| FEED
```

Context retains provenance, scoped identities, revisions, time validity and access
controls. Conflicting evidence stays visible; a maintenance note or suggestion is
not automatically verified truth, an approved procedure or permission to execute.
New evidence supplements the record rather than rewriting history. See
[business relationships and document provenance](docs/business-relationships-and-documents.md).
The specific ML approach remains undecided; that does not make context help or
enrichment optional product capabilities.

## Architecture

The solid paths below describe implemented compositions. Business collection still
uses the transitional Python runner; native Rust replacement primitives exist but
are not yet composed as scheduled business instances. Dashed paths explicitly show
planned work. Neither a broker nor a UI owns the evidence journal.

```mermaid
flowchart LR
    PLC["PLC / OPC UA server"]
    API["Business API / openMAINT"]
    PY["Current Python read runner and durable outbox"]
    UI["kyubi open: F1-F6 / CLI"]
    CFG["Reviewed connection / collection / mapping revisions and settings"]
    subgraph Collector["Kyubi collector process: kyubi run"]
        SRC["Native read-only Source adapter"]
        ING["Optional authenticated loopback business ingress"]
        WR["Sole raw WAL writer"]
        RAW[("Raw WAL: sealed observations / gaps / runtime decisions")]
        PUB["Kokonoe: JSON / Sparkplug projection"]
        OPS["Measured operational snapshot cache"]
        SRC --> WR
        ING --> WR
        WR --> RAW
        RAW --> PUB
        WR --> OPS
    end
    PLC --> SRC
    API --> PY
    PY -->|"durable receipt after WAL sync"| ING
    UI -->|"review and save"| CFG
    CFG -->|"startup / supported audited activation"| Collector
    RAW -->|"read-only evidence"| UI
    OPS -->|"F2 / status; freshness labelled"| UI
    PUB --> MQ["External MQTT broker: telemetry"]
    RAW --> PQ["Sealed-segment Parquet CLI export"]
    CFG -->|"mapping / collection apply audit"| MAP[("Separate mapping audit WAL")]
    RAW -.->|"planned outbound replication"| NEXO["Nexo: planned fleet / sites / users"]
    RAW -.-> VALID["Planned fast / slow validation and fact ledger"]
    classDef evidence fill:#153e4a,color:#ffffff,stroke:#48b8ba
    classDef planned fill:#35313f,color:#ffffff,stroke:#c8a2d5,stroke-dasharray:5 5
    class RAW,MAP evidence
    class NEXO,VALID planned
```

Two-way device and business communication is required product scope. Enabling
writes for a particular installation is an explicit authorized deployment choice;
read-only installations remain valid. Audited device writes have a separate
process, identity, policy and write WAL.
Kokonoe publishing does not grant writes. The current executable driver is an
explicitly opted-in **loopback OPC UA simulator** profile; secured production
writes and CMMS end-to-end mutation are not qualified.

```mermaid
flowchart LR
    CLIENT["Requester and separate approver"]
    MQTT["Separate command MQTT transport"]
    subgraph Gateway["kyubi-gateway: separate opt-in process"]
        COORD["Shared command coordinator: policy / expiry / ownership"]
        AUDIT[("Write WAL: intent / review / attempt / outcome / confirmation")]
        DRIVER["Isolated single-attempt OPC UA write driver"]
        COORD -->|"seal before dispatch"| AUDIT
        COORD --> DRIVER
        DRIVER -->|"accepted / rejected / uncertain"| COORD
    end
    CLIENT --> MQTT --> COORD
    DRIVER --> SIM["Allowlisted loopback simulator target"]
    SIM --> READ["Normal read Source -> raw WAL"]
    READ -->|"independent sealed readback"| COORD
    classDef audit fill:#4a3315,color:#ffffff,stroke:#e3ac55
    class AUDIT audit
```

Native acceptance is not confirmation. A possibly dispatched write retains its
uncertain outcome and ownership until reconciled; it is never blindly retried.
Readback confirms an observed value, not physical actuation or sole causation.
See the [gateway guide](docs/command-gateway.md) and [concurrency limits](docs/concurrency.md).

The [ADR reading guide](docs/adr/README.md) indexes the architecture decisions/proposals and their
amendments, source evidence and remaining limits. Original proposals and milestone
names are historical; they are not a current feature/support matrix.

## Implementation boundaries

| Layer | Current owner and boundary |
|---|---|
| Domain and application contracts | [kyubi-core](crates/kyubi-core/src/lib.rs): identities, records, hashing, ports, mapping/ontology, configuration and evidence contracts; no runtime, SQL or protocol I/O. |
| Audited command application | [kyubi-command](crates/kyubi-command/src/lib.rs): scalar/business coordination, review, durable ownership and reconciliation behind ports; no native network driver. |
| Infrastructure and adapters | WAL, filesystem publication, security preparation, configuration SQLite, JSON ingress, native OPC UA, MQTT and Parquet crates implement their owned boundaries. |
| Composition | [kyubi-bin](crates/kyubi-bin/src/main.rs) composes collection, CLI, bundled web and the retained TUI; [kyubi-gateway](crates/kyubi-gateway/src/main.rs) composes isolated writes. Existing bin modules also contain orchestration/I/O; documentation does not certify that all reusable logic is already extracted. |
| Presentation | [Bundled web](web/README.md) is the primary six-workspace interface over [kyubi-web](crates/kyubi-web/src/lib.rs). The existing [TUI](crates/kyubi-tui/src/shell.rs) is preserved with new feature development frozen. |
| External plugins | [Business process contract](docs/plugin-process.md): bounded read planning/page decoding with a Rust host and Python interoperability fixture. Local package review/install/reopen is verified. [Source-v1 preparation](docs/designs/2026-11-09-013-web-onboarding.md#r2-as-built-progress--source-process-boundary-unfinished-collector-integration) adds bounded long-lived read sessions and shared child lifecycle; it is not yet a registered collector or a working PLC4X/egress-plugin installation workflow. |

The [architecture dependency test](crates/kyubi-bin/tests/architecture.rs) specifies
actual crate allowlists, including shared filesystem/security/configuration and
OPC UA type utilities. It checks dependencies; it does not prove full SOLID,
operator workflow or security compliance by itself.

## What works today, and what remains

| Capability | Implemented scope / remaining work |
|---|---|
| Local evidence | Sealing, hash verification, replay/import, acknowledged-head protection, explicit gaps and supported historical recovery. [WAL design](docs/adr/0003-wal-storage-format.md). Retention/compression and physical power-loss qualification remain open. |
| Native connections | Reviewed OPC UA setup, collection/mapping, existing connection/source settings and supported audited source handover. [Setup guide](docs/adapter-connection-setup.md). Registry currently wires the native OPC UA implementation; installed-package discovery, second OPC UA implementation and generic business wizard are unfinished. |
| Kokonoe | MQTT JSON and Sparkplug B from sealed data, with persisted contiguous delivery positions. [Broker guide](docs/weft/README.md). It is a client of an external broker, not an embedded broker or device-command subscriber. |
| Parquet | CLI export of one acknowledged sealed segment, typed scalar/gap fields and original record hashes. [Current export slice](docs/adr/0010-parquet-export.md#first-cli-slice). Mapping enrichment, automatic partitioning/export and cloud delivery remain open. |
| Business reads | Authenticated durable ingress, Python SDK and read-only openMAINT preview/reviewed snapshot traversal with durable outbox. [SDK](connectors/python/README.md), [openMAINT](connectors/python-openmaint/README.md). Polling snapshots do not establish complete change/deletion history. |
| Native business host preparation | [HTTP GET](docs/native-http-read.md), [process exchange](docs/plugin-process.md), [generic JSON/traversal](docs/generic-json-snapshots.md), [compatible outbox](docs/native-delivery-recovery.md) and [retained-page delivery](docs/native-page-delivery.md). Active business runner migration, recurring instance composition and generic setup remain unfinished. |
| Business actions | Typed request/review/execution coordinator, resource ownership, WAL evidence resolution and readback contracts exist. [Action scope](docs/adr/0030-business-workspace-and-actions.md). Business-tab action input, authenticated vendor dispatch and disposable-order independent readback remain unfinished. |
| Model and ontology | F5 shows applied model bindings; F6 shows ontology classes/measures/rules. Reviewed meaning is separate from collection and source identity. Company-schema import, richer business relationships/documents and classifier workflows remain planned. |
| Business search | Bounded session-local WAL record-ID index; rebuilt for each reader session. Persistent indexed business queries are planned. |
| API and validation | Core ports and canonical check record types exist, but [kyubi-api](crates/kyubi-api/src/lib.rs) and [kyubi-checks](crates/kyubi-checks/src/lib.rs) are placeholders. A served rows API and complete fast/slow validation engine are not implemented there. |
| Nexo / cloud | Import-mode WAL verifies existing envelopes and rejects forks. Fleet identities, site-scoped users, network sync, audited remote rollout and cloud recovery remain planned. [Nexo roadmap](docs/delivery-roadmap.md). |

## Evidence, fast path and slow path

Source observations are durably sealed before downstream projections. Gaps and
recovery references describe detected loss and recovery; they do not guarantee a
source disclosed every change or explain unobservable upstream loss.

The planned **fast path** performs bounded deterministic quality, unit, rate,
range and spike checks against commissioned identities. The planned **slow path**
adds measurement-specific windows: Goertzel for expected frequencies, FFT for
spectral surveys, fitted AR poles with Laplace-domain mapping where applicable,
and conservation checks across related measurements. Verdicts reference original
WAL ranges. Classification proposes bindings for human review; it never grants
write permissions or silently edits ontology. These analytics/ML decisions remain
deferred. A planned fact ledger would link evidence, verdicts and reviewed meaning.

Egress adapters consume sealed evidence: live MQTT/Sparkplug and historical Parquet
are current paths. Arbitrary database/historian/cloud outputs require their own
adapters and acceptance evidence; they are not implied by the neutral Sink port.

## Install and open a workspace

Start with the [release package guide](docs/install.md). Candidate targets are
Windows x64, Linux x64, Linux ARM64 and Apple Silicon. A local optimized Windows
install/upgrade rehearsal is recorded; release downloads, Pi hardware and broader
platform/soak evidence remain tracked in the [verification roadmap](docs/verification-roadmap.md).
Linux container checks are scoped tests, not proof of ARM hardware support.

Legacy terminal entry: run `kyubi open` in an interactive terminal. With no workspace/default configuration,
it offers workspace creation using an existing empty WAL directory on a supported
filesystem. Select an existing workspace with `kyubi workspace use <directory>`.

| Key | Workspace |
|---|---|
| F1 | Configure connections, collection, mappings and reviewed settings |
| F2 | Operate: measured source freshness, traffic and publication backlog |
| F3 | Inspect: original WAL evidence and links |
| F4 | Business: observations grouped by source/resource |
| F5 | Model: applied plant bindings |
| F6 | Ontology: configured classes, measures and rules |

Use the [connection walkthrough](docs/adapter-connection-setup.md) for the supported
OPC UA path: add/test, discover, select collection, review/apply, then `kyubi run`.
Saving a proposal or browsing a server does not start collection. Shift+B in F1
uses the configured [openMAINT compatibility preview](connectors/python-openmaint/README.md);
it is not a generic business connection wizard. `kyubi open` does not replace the
collector process. `kyubi status`, `kyubi read` and `kyubi verify` provide separate
noninteractive inspection. There is no standalone `kyubi operate` command.

See [getting started](docs/getting-started.md), [Windows/PowerShell](docs/windows.md),
[local demo](docs/workspace-demo.md) and [shortcuts](docs/workspace-shortcuts.md).

## Configuration, security and storage

Numeric host policy uses a local revisioned [settings database](docs/runtime-settings.md).
F1 now exposes **Add connection (Shift+A)** as a visible action. Connection setup
retains entered values through Back navigation, separates basic/defaulted settings,
and asks before discarding edits. See [the setup guide](docs/adapter-connection-setup.md#connection-setup-navigation)
for keyboard/mouse scope and certificate steps. This does not add business setup
or independently installed adapter packages.

F1 Ctrl+G and reviewed TOML export/import share schema, revision history and stale-edit
protection; the file is a reviewed candidate, not a silent live override. Runtime
policy requires restart; the separate gateway must explicitly select that repository
and restart too. Connection/mapping bundles retain their own authority.

F1 Shift+P exposes component-owned ingress, publishing and native command-driver
settings. Existing connection settings use Shift+E; focused source settings use
Ctrl+E. File/F1 review shares validation and precise activation wording. See the
[configuration audit](docs/configuration-audit.md) for remaining inventory and
file/web/actual-consumer acceptance. Full configuration closure is not claimed.
Inspect/read page, scan, filter and preview controls are available as
`inspection.*` in that same F1/file workflow. Reopen the terminal to activate them;
the next CLI read captures the new values without restarting collection.

[Shared certificate preparation](docs/shared-certificate-preparation.md) supplies
bounded inspection, review and protected storage to OPC UA and HTTPS profiles;
their protocol trust rules remain separate. HTTPS business setup remains planned.
Credentials are references; explicit trust and separate command approval remain
mandatory. Protected files and TLS support do not establish encrypted-at-rest WAL,
complete identity management or production security qualification.

WAL, outbox, settings and delivery positions have different authorities. Outbox
SQLite recovers transport delivery; it is not business truth. Operations snapshots
are expendable measurements, not audit. Storage location and filesystem must be
reviewed for the target host/VM/cloud; an external disk is not automatically safe.
The [regulated WAL matrix](docs/regulated-wal.md) maps controls and missing evidence
to GAMP/GMP/CFR requirements; each deployment requires intended-use validation.

## Development and current priorities

Read [rules.md](rules.md), the [AI contributor playbook](AI_PLAYBOOK.md) and
[per-pass checklist](docs/development-checklist.md) before each pass. Create/resume
an observable [story](docs/stories/README.md) and separate
[ADR-aligned design](docs/designs/README.md) before implementation. Every technical
document must include an explanatory diagram under the
[technical documentation contract](rules.md#technical-documentation-diagram-contract).
Present each technical design for discussion and record explicit approval of its
revision/scope before development under the [design approval gate](rules.md#technical-design-discussion-and-approval-gate).

The [delivery roadmap](docs/delivery-roadmap.md#accepted-correction-order-2026-11-05)
retains the accepted order: configuration closure, installed adapters, native
scheduled business connections, audited CMMS web actions, relationships/indexing,
packaging/storage lifecycle, then Nexo. ML remains deferred. Cross-platform,
security, regulated deployment and hardware qualification stay in the separate
[verification roadmap](docs/verification-roadmap.md).

Use the [pinned toolchain](rust-toolchain.toml), scoped formatting/Clippy/tests and
disposable fixtures under the checklist. [Named Linux checks](docs/platform-checks.md)
do not imply a full workspace/release gate. This README/ADR review is documentation
inspection, not a new runtime, security, hardware or compliance certification.
