# Kyubi delivery roadmap

Current interface decision (2026-11-09): web is primary; CLI supports administration
and recovery; new TUI feature development is frozen. Older TUI references below
record implementation history; pending operator deliverables are web deliverables,
not a requirement to build both. The current settings port exposes existing connection, signal-read, component
and runtime-policy settings through their existing Rust actions. Then continue the approved
web child workflows; unavailable adapter/schema/business flows remain open.


Current operator checkpoint (2026-11-09): the connection-setup repair was delivered;
the user rejected the subsequent S1–S8 visual outcome as crowded and unclear.
Functional checks in [PASS-009](stories/2026-11-08-009-tui-visual-contract.md)
do not establish accepted UX. The user selected web as the primary-interface
direction and requested implementation planning rather than more prototypes.
[Web parent and seven children](stories/2026-11-09-002-web-operator-workspace.md)
and [architecture r1](designs/2026-11-09-002-web-operator-workspace.md) were explicitly
approved for implementation under [ADR 0036](adr/0036-web-primary-operator-interface.md).
The native web review copy and [010 usability repair](stories/2026-11-09-010-web-usability-and-context.md) have scoped verification; full child workflows
remain open in the parent evidence record. Configuration, installed
adapters and generic business setup remain unfinished. Preserve CLI/TUI/data while
the web shell and complete operator flows are built under approved designs.

```mermaid
flowchart LR
    DEMO["Current checkpoint: approved native web review slice"] --> RECHECK["Secure bundled shell and shared theme; full acceptance open"]
    RECHECK --> CONFIG["1 Setup / approved Model schema / Configure / TQL"]
    CONFIG --> ADAPTER["2 Installed adapter lifecycle: unfinished"]
    CONFIG --> VIEWS["Operate / Inspect / Business / Model / Ontology child flows"]
    ADAPTER --> BUSINESS["3 Native business connections"]
    BUSINESS --> WRITE["4 Audited CMMS actions"]
    WRITE --> CONTEXT["5 Relationships / documents / indexing"]
    CONTEXT --> DELIVERY["6 Packaging / storage recovery"]
    DELIVERY --> NEXO["7 Nexo / cloud coordination"]
```

The arrows show development order, not runtime data or permission to start new
implementation. Each step retains its full acceptance and approval gates below;
platform and regulated-environment qualification run on the separate evidence track.

Development continues while access and hardware checks wait on the
[verification roadmap](verification-roadmap.md). Each change still passes its
own scoped tests before it is pushed. Each support claim has its own release
gate.

OPC UA setup now adds connections to established workspaces through the existing
combined revision transaction, preserving active mappings/collection and clean
retained drafts. A Windows secured simulator rehearsal covered setup callbacks,
reopen, selection/apply, a real source reading and verified disposable WAL.
Generic business setup and manual native-terminal/live-handover qualification
remain open; see [setup status](adapter-connection-setup.md).

Secured OPC UA preparation is part of Add connection: optional managed PKI,
reviewed client identity creation/public certificate display and explicit review
of an observed server leaf. Existing material is never silently replaced.
The PLC owner's client-trust decision remains external to Kyubi.

The [native HTTP GET primitive](native-http-read.md) is implemented and fixture
tested. Native delivery/checkpoint composition and compatibility migration remain
the next Rust integration-host slice; the TUI still uses its compatibility runner.

The [native delivery recovery track](native-delivery-recovery.md) now includes
strict retained-key receipt validation, native v1 SQLite page storage and
disposable bidirectional Python recovery/owner-fencing tests. Native delivery
now also has [authenticated retained-page recovery](native-page-delivery.md)
verified through the sole WAL writer. [Generic JSON decoding and shared traversal](generic-json-snapshots.md)
are implemented; live instance/runtime composition remains pending and the active
runner has not switched.

## Accepted correction order (2026-11-05)

The configuration backend/editor is implemented but **milestone 1 is unfinished**.
Use the [carried-forward acceptance checklist](configuration-audit.md#carried-forward-acceptance-checklist-complete-configuration-requirement),
not a replacement checklist scoped to whichever component was last changed.

1. Complete configuration: classify production tunables, file/web parity,
   central owned defaults, effective-consumer evidence and safe compatibility.
2. Complete installed-package adapter setup/lifecycle, including independent
   same-protocol OPC UA and external-process proofs. Shared setting declarations
   needed by item 1 are a dependency, not permission for vendor-specific host fields.
3. Complete native scheduled business connections for generic JSON and vendor plugins.
4. Audited CMMS web write-back with separate approval and independent readback.
5. Business relationships, ontology/document evidence and persistent query indexing.
6. Packaging/update/rollback and storage retention/backup/recovery; benchmark compression.
7. Nexo IDs, site-scoped users, separate collectors/WALs, outbound synchronisation,
   then audited rollout/command oversight and cloud recovery.

Every applicable pass includes consistent web UX, security/resource review, scoped
regressions, documentation and verified private delivery. Platform/hardware and
GMP/GAMP/CFR qualification remain a separate evidence track. ML is deferred.
Supporting commits do not close these outcomes or waive unfinished acceptance.

Configuration support now includes file/F1 native history request limits and
line-ending-portable declaration bindings. Non-default settings survive reviewed
activation and reopen; worker tests cover request/rate/retry consumption. A
configurable pending-key budget now waits for durable confirmation without blind
eviction. The Linux history-capable CLI fixture recovered a network outage with
three entries and non-default requests, with complete source-order WAL readback.
Windows secured setup uses the separate no-history simulator; it does not qualify
secure historical recovery. Remaining inventory is still open; see the evidence and full
checklist in the configuration audit. Installed-package adapter work remains
next in the accepted order after the configuration contract is satisfied.

## Current operator priority (2026-11-05)

The resumed sequence starts with [scoped platform checks](verification-roadmap.md),
then the [configuration/coupling audit](configuration-audit.md), before extending
the shared connection wizard. The audit distinguishes deployment policy from
fixed protocol constants and defines the configuration-repository migration gates.
It does not authorize replacing current stores without compatibility evidence.

Business UX must also implement [asset/event, ontology and document links](business-relationships-and-documents.md).
These are accepted requirements; the current sparse Business view does not yet
provide them. Integrate readable source-declared fields and relationships in each
applicable pass, not a later cosmetic cleanup.

Finish an adapter-driven connection workflow before expanding vendors or cloud
features. Supporting transport/receipt code does not count as working setup.

1. Shared installed-adapter declarations and host-owned setup actions.
2. Add connection in new and established workspaces: choose adapter, configure,
   test, discover/declare resources, select data, review and activate.
3. Prove OPC UA and generic HTTP/JSON business connections through that workflow,
   including reopen, ongoing collection and sealed WAL evidence. Complete the
   native delivery work needed by this path, rather than treating it as a detour.
4. Vendor plugins, custom schema discovery, reviewed model/ontology mappings and
   drift handling. openMAINT consumes the shared contract; it does not define it.
5. Audited operator and MQTT writes, fresh PLC readback/reconciliation and
   qualified disposable CMMS execution.
6. Storage lifecycle and portable installation/releases, followed by read-only
   Nexo, remote operations and cloud recovery as detailed below.

Every operator-facing pass includes consistent web layout/spacing, semantic
colours and text cues, keyboard behavior, loading/empty/error states, structured
tables/details/relationships instead of raw JSON, and workflow verification.
Reusable presentation components evolve with each slice; there is no separate
later UX-cleanup milestone. [Setup implementation status](adapter-connection-setup.md).

The rows below retain technical baseline and long-term acceptance details.

The accepted [business schema workflow](business-schema-workflow.md) adds
connection-scoped standard/custom-field discovery, reviewed model/ontology
mapping, schema drift review and protected actions. Build discovery after native
delivery migration; integrate mapping into web setup and protected actions into
audited CMMS write-back. The linked slices include concrete acceptance tests.

| Order | Build | Complete when |
|---|---|---|
| Rust integration host | Generic endpoints and vendor plugins share one Rust runtime. Bounded JSON projection, read-only process supervision, typed read results and openMAINT's pure vendor entry point are implemented. Next: native transport/delivery/checkpoints and compatibility migration. See [JSON flows](json-flows.md) and [plugin process contract](plugin-process.md) for current limits. | A generic JSON fixture and a vendor-plugin fixture use the same host guarantees. Python is optional; existing profiles, source revisions, pending outbox entries and checkpoints survive migration. |
| Parquet export | The sealed-segment CLI export shipped and passed independent DuckDB readback. Mapping enrichment and automatic partitioning remain open in [ADR 0010](adr/0010-parquet-export.md). | DuckDB reads typed values, quality, gaps, and WAL references. Re-exporting the same sealed range with the same inputs produces the same logical rows. |
| TUI setup | Workspace bootstrap, storage checks, and the first secured OPC UA connection workflow shipped. Configure can preview a preconfigured openMAINT profile and run a reviewed snapshot traversal. Profile editing and reviewed setup in established workspaces remain open. | An operator can test OPC UA and read-only openMAINT connections, select data, and see the first sealed record. |
| Audited CMMS write-back | Business ledger, per-instance worker supervision and exact raw-WAL evidence resolution are implemented with native fixtures. Next: compose authenticated intake, bounded admission and dispatch guards; qualify the openMAINT workflow adapter; add Business-tab input. Live metadata identifies Reschedule as a workflow action, with mutation semantics still unqualified. | A disposable work order goes through separate approval, durable audit, and independent readback. Duplicate and ambiguous outcomes are covered. |
| Read-only Nexo | Add stable organisation, site, collector, and asset IDs. Keep collector assignment separate from location. Add site-scoped access and a web site selector. | Two Kyubi collectors report outbound with separate WALs. Nexo shows freshness, active revision, WAL head, and Kokonoe delivery lag to authorised users. |
| Cloud sync and remote operations | Add verified catch-up, backups, residency controls, reviewed configuration rollout, and command routing. | Restore and catch-up preserve chain identity. Kyubi enforces ownership, expiry, and policy locally and independently confirms write outcomes. |

Kyubi owns source adapters, evidence, and local execution. Kokonoe publishes
sealed data through MQTT and Sparkplug B. Nexo coordinates sites. Keep these
boundaries vendor-neutral and expose application actions shared by web and CLI, preserving existing TUI callers.

Generic endpoint connections use configuration for HTTP polling/webhooks and
inbound/outbound JSON mappings. Vendor-plugin connections add system-specific
discovery, pagination, SDKs and workflow semantics. Neither path duplicates host
durability, limits, health, supervision or authorization. Reusable flow templates
come after the underlying configuration/activation contract is stable.

The reusable business adapter/runtime belongs in Rust. Vendor plugins may use
Python, Java, C#, Rust or another language through a bounded versioned contract.
The existing Python HTTP/traversal/outbox runner is transitional: migrate those
shared responsibilities to the Rust host while preserving profiles, revisions,
outboxes and checkpoints. This is part of business runtime composition before
switching the TUI to the new host; see ADR 0029's language boundary correction.

ML classification, the REPL, and logo redesign are deferred. Patent preparation
can proceed confidentially alongside development.

Shared certificate preparation is extracted and exercised with secured OPC UA
and HTTPS CA-root consumers. See [evidence and limits](shared-certificate-preparation.md).
Next connection-setup slice remains native generic HTTP/JSON registration with
authentication references, resource selection and durable delivery; HTTPS setup
UI and mTLS must not be inferred from the shared certificate library.

### Delivery continuity (2026-11-06)

The user explicitly authorized continuing with local commits if GitHub cannot
be reached. Retain normal scoped gates and separate commits. Keep failed/pending
pushes visible and retry delivery when reachable; do not hold unrelated local
implementation waiting for connectivity or imply a local commit was pushed.
The complete configuration acceptance checklist remains the current milestone.

### Host configuration handoff to adapter declarations (2026-11-06)

The listed host deployment budgets now have a version-4 file/F1 schema, immutable
revision history and captured consumers: collector lookup/dedupe defaults, WAL,
HTTP ingress, publishing host timing, command host timing/readback scans,
presentation/workbook output and admission budgets. See the exact acceptance
status in configuration-audit.md. This is not installed-package adapter hosting.
The next implementation is adapter-owned declaration/file/TUI coverage: existing
OPC UA and MQTT/Python settings retain their current authorities until a tested
migration. Do not add vendor switches or protocol fields to shared host policy.
The full milestone-1 checklist stays open for that dependent adapter coverage.

### Shared adapter settings work in progress

Versioned typed descriptors now feed common file preflight and the existing form;
OPC UA metadata belongs to its adapter. Candidate files can preload F1 without
bypassing testing/review or installing executable code. This is not package
hosting or completion of the adapter settings checklist. Keep runtime tuning
migration, provider dispatch, same-protocol replacement and external-process
collection/WAL acceptance together on the existing complete checklist.

The adapter browse-settings slice carries root/depth/node limits from the shared
form through preview and both connection activation paths into reopened discovery.
Historical omitted options retain their prior interpretation. This covers three
OPC UA settings, not all adapter tuning or installed-package extensibility;
remaining session/subscription/reconnect/queue and MQTT/Python settings stay open.

Per-device native OPC UA publication/lifetime, reconnect, operation timeouts,
gap heartbeat and delivery queue fields now join the same declared file/F1 path
and existing reviewed revision. Existing adapter validation still owns cross-field
and platform constraints. This extends the browse-settings slice; it does not
close channel-level controls, remaining operational constants, MQTT/Python tuning,
existing-connection editing or the installed-package/operator acceptance contract.

Native delivery sizing floor and publish margin are now declared settings rather
than global operating constants. The captured policy controls initial validation
and server-revised sizing, with existing byte caps/Overflow gaps preserved. Native
F1 activation/reopen and an explicit secured subscription test verify non-default
values. Remaining native operating constants and the full configuration/adapter
acceptance checklist stay open.
