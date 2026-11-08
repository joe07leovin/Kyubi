# ADR 0029: Shared business connector platform, isolated vendor plugins

> **Current reading (2026-11-08):** Rust owns target shared host; Python remains current
> preview/traversal runner. Native GET, process decoding, generic snapshots and page
> delivery/storage exist as supporting slices (0032); scheduled instances/shared business wizard
> and qualified vendor workflows remain unfinished.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Gates 1–3 implemented for local durable business delivery; real vendor integration and release qualification remain pending.
- **Date:** 2026-11-04
- **Extends:** ADR 0005; preserves ADR 0011 adapter boundaries.

## Context

CMMS is the first business integration, not the boundary of the framework.
REST-capable ERP and other business systems should reuse HTTP and ingestion
mechanics without inheriting openMAINT URLs, status names or schemas. Shared
transport does not imply shared business meaning. Other transports can be added
later behind the same observation/ingestion contract.

## Layers and ownership

### Custom-field discovery and review (2026-11-05)

Adopt the [business schema workflow](../business-schema-workflow.md) for
connection-scoped standard/custom-field discovery, reviewed model/ontology
mappings, schema drift and protected actions. Vendor metadata stays in plugins;
Rust owns validation, revision control and audit. Missing metadata never grants
write permission, and signature requirements cannot be bypassed by JSON mapping.
This is planned work; existing read contracts do not yet implement discovery.

### Generic endpoints and vendor plugins (2026-11-05)

Keep both connection paths: a generic endpoint adapter configured with bounded
declarative JSON mappings, and isolated vendor plugins for specialized behavior.
They share the Rust host's identity, secret references, limits, scheduling,
durability, delivery checkpoints, supervision, health and authorization. An
endpoint is a configured address/connection instance; its adapter implements the
protocol. A JSON mapping describes data shape and does not replace either one.

Common field selection, renaming, required-field/type checks and nested output
should require no plugin code. Inbound and outbound mappings are independently
versioned and reviewed. Preserve submitted source evidence and its revision;
derived mappings must not rewrite WAL records. Outbound publication starts from
sealed evidence. Mutating a business resource remains a separately approved
command even when its API accepts ordinary JSON. No unrestricted scripts,
arbitrary mutation methods or automatic approvals belong in mapping configuration.

The first implementation slice is a pure bounded Rust JSON projection. HTTP
endpoint hosting/polling, identity extraction, flow activation, templates and
plugin process hosting follow; the projection alone enables none of those.

### Language boundary correction: Rust host ownership (2026-11-05)

The user clarified that the reusable business adapter and host runtime belong
in Rust. Vendor plugins may be Rust, Python, Java, C# or another language through
a versioned, bounded process/wire contract. Python is optional plugin support,
not a dependency of the generic business runtime. openMAINT is the first vendor
plugin; CMMS, CRM and ERP reuse the same Rust adapter boundary.

Rust owns lifecycle/scheduling, resource budgets, supervision, common transport
services, secret-reference handling, retry policy, durable delivery/checkpoints,
authentication/authorization, approval, execution ownership and WAL audit.
Plugins own vendor capabilities, endpoints and schemas, continuation/revision
semantics, parameter translation and action/readback interpretation. A required
vendor SDK stays isolated in its plugin; host budgets and authorization still
apply. A plugin cannot own the WAL writer or approve/retry its own mutations.

Current implementation differs from this target: shared HTTP, traversal, SQLite
outbox and delivery orchestration still run in the Python SDK, and the TUI
launches that runner. Rust already owns durable ingress, WAL, command ledger,
worker supervision and evidence resolution. The Python runtime is a transitional
implementation to migrate, not the final host architecture. Earlier Python SDK
gates below describe shipped preparation and are superseded for future runtime
ownership by this decision.

Migration must preserve existing profiles, instance IDs, submitted bytes and
revision hashes, checkpoint/outbox contents, duplicate receipts and WAL history.
Define the language-neutral plugin protocol, implement its Rust host, qualify
openMAINT through it, then switch the TUI. Keep the old path usable until
cross-runtime recovery and compatibility tests pass; do not silently reinterpret
or discard pending Python outbox entries.

| Layer | Owns | Must not own |
|---|---|---|
| Connector configuration/control | Installed plugin selection, instance identity, resource selection, secret references, schedules, limits, config digest, lifecycle and audit | Vendor schemas, executable scripts embedded in config, credentials in audit records |
| Shared HTTP infrastructure | TLS verification, request/response limits, timeouts, cancellation, safe retry/backoff, Retry-After handling, pooled connections, auth strategies, redacted diagnostics | Work-order semantics, vendor URLs, universal pagination assumptions |
| Vendor plugin | Supported API version, endpoint paths, discovery, authentication/session quirks, page traversal, change detection, source IDs and revisions | WAL files, MQTT publication, independent retry engines or copies of the HTTP client |
| Shared connector runtime | Bounded polling, cancellation, durable outbox/checkpoint coordination, instance health, supervision and common delivery to Kyubi | A switch statement containing every vendor's API/business rules |
| Rust durable ingress | Admission/validation, source identity scope, revision/content conflict handling, acknowledgement after the existing WAL writer syncs | Vendor-specific REST calls, database writes outside the WAL, bypassing single-writer ownership |
| Domain projections | Common CMMS asset/work-order views, separate ERP views, reviewed equipment links and versioned publication | Mutating raw observations, treating every entity as a sensor, automatic ontology or permission changes |

The Python connector SDK supplies HTTP infrastructure and the polling/runtime
helpers. Each vendor is an independently installable plugin; the runner injects
shared services into it. The SDK is infrastructure, not another vendor adapter.
Vendor plugins do not depend on each other. On the Rust side keep native protocol
construction in the composition root, domain decisions in core, and ingress and
publication adapters separate. Reconcile these explicit shared-infrastructure
boundaries with ADR 0011 rather than making adapters depend on adapters.

Use narrow plugin capabilities: discover resources, read a bounded page, extract
stable identities/revisions and expose checkpoint semantics. Not every API has
change feeds, revisions, deletion events, authentication renewal or the same
pagination. Plugins declare capabilities. A declarative profile may configure a
simple API; richer vendor behavior belongs in a plugin, not a growing config DSL.
Do not promise that changing only a base URL connects an arbitrary CMMS/ERP.

## Data and durability

```text
CMMS / ERP API
  -> vendor plugin using shared HTTP services
  -> shared connector runtime / bounded durable outbox
  -> Rust durable ingress
  -> existing WAL engine / sole writer
  -> after-seal domain projection and reviewed equipment links
  -> existing Kyubi Host JSON publication
```

Define a versioned business-observation envelope before implementing ingress:
instance/scope, entity kind, external ID, source revision, optional source update
time, locally assigned receipt time, connector config digest, payload encoding,
content digest and submitted source payload. Preserve the exact bytes submitted
by the connector. Parsing an API page into an entity does not preserve the original
HTTP wire bytes; declare that boundary and any canonicalization explicitly.
Vendor-specific fields remain available. Semantic normalization happens after
sealing; retain original status alongside any reviewed common status mapping.
An ERP purchase order does not become a CMMS work order through field renaming.

Do not force work orders into numeric sensor channels. Decide the canonical
business record kind and encoding once with independent known answers. Reuse the
WAL engine, batching and acknowledgement ownership; there is no sidecar WAL
writer or second business journal. ADR 0005's HTTP ingress and 72-hour/5-million-ID
window are proposals, not implemented guarantees. The current API stays read-only;
a separately scoped local ingress adapter must be explicitly designed/enabled.

Identity is scoped by source instance, entity kind, external ID and revision.
Same identity/content returns the original sealed RecordRef; different content
is a conflict, never last-write-wins. Prefer native revision/change IDs; otherwise
declare deterministic payload hashing and polling limitations. Seal before
acknowledgement. Advance a page cursor/high-water mark only after every item in
that page is durably accepted, with outbox/checkpoint recovery defined together.
Stable ordering, overlap windows and tie-breakers are plugin capabilities, not
assumptions hidden in the HTTP client. Repeated identical observations must not
become new revisions merely because receipt time/config revision changed.

A bounded SQLite outbox/checkpoint is transport recovery state, not authoritative
business history. Retain entries until durable acknowledgement, stop polling on
capacity exhaustion, and document restart rebuild/dedupe retention. Never silently
resend an expired dedupe identity as if exactly-once behavior still applied.
Snapshot polling cannot recover intermediate changes or deletions an API does
not expose. Outages and those capability limits must remain visible.

Equipment links use reviewed external asset IDs with site/instance scope, not
name similarity. Unlinked data remains unlinked. JSON business events carry an
explicit schema, external identity, config revision and WAL RecordRef. Sparkplug
business-object encoding is not implied by the existing metrics implementation.

## PaaS principles, proportionate deployment

Adopt reusable provisioning profiles, instance isolation, secret references,
capability discovery, quotas, versioned config, desired/active state, lifecycle,
health and audit. Start as a modular local runtime with separately supervised
connector instances; do not build a hosted SaaS control plane, Kubernetes stack
or a service per helper. SDK/vendor dependency conflicts can justify separate
Python processes without changing durable ingress or domain contracts.

Scope cursors, outboxes, dedupe, quotas and secret access by connector instance.
This is not a claim that full multi-tenant authorization or distributed leasing
exists. Initially allow one owner per instance/checkpoint and test concurrent
starts; distributed execution requires fencing before it is supported.

HTTP sharing covers bounded mechanics. Pagination links and redirects cannot
silently change origin while forwarding credentials; TLS remains verified outside
explicit loopback fixtures. Authentication renewal is a strategy. Retry only safe
reads or explicitly idempotent operations, with bounded budgets; 401/403 and
schema failures must not loop forever. CMMS/ERP write-back remains a separate,
authorized command path, not a feature enabled by a generic REST client.

Extend existing activation records/supervision and Operate/Inspect interfaces.
A successful authenticated poll returning zero entities is healthy idle, not a
failed sensor-readiness test. Do not require business systems to emit a reading
per configured PLC channel. Hot configuration must replace only affected workers,
retain old active config on failure, and audit intent/outcome without secrets.

## Ordered implementation gates

1. Pure business contract, plugin capabilities, scoped identity/checkpoints and
   conformance fixtures. Set canonical encoding only when the shape is settled.
2. Shared Python HTTP/runtime SDK against two incompatible synthetic APIs: one
   offset-based CMMS and one cursor-based business API. Exercise credentials,
   pagination, 429, malformed pages, ordering, cancellation and isolation. Fixtures
   are explicitly not proof of a real openMAINT/ERP connection.
3. Rust durable ingress through the existing writer; outbox/ack/checkpoint,
   duplicate/conflict, restart and concurrent-owner proof. No acknowledgement
   before sync; no cursor advance before complete page acceptance.
4. Real openMAINT plugin against a pinned/documented API instance, reusing SDK
   mechanisms. Avoid reinstalling heavy local Docker environments. A real service
   endpoint is a prerequisite; never label a mock as the real CMMS.
5. Reviewed asset links, common CMMS projection, versioned Kyubi Host JSON and visible
   connector health/audit in the existing unified TUI. Then demonstrate a second
   platform/profile without modifying core or the shared runtime.
6. Supported audited live changes and a repeatable cross-platform recovery demo.

Gate 1 supplies pure identity/admission/page-completion types, a strict JSON wire
adapter and a Python reference producer. It exposes no ingest endpoint or durable
acknowledgement. Submission hashes are not canonical WAL record encodings. Each gate is a small scoped
commit with tests proving its abstraction against actual consumers. No full local
workspace gate, ignored tests, private model work or speculative framework rewrite.

## Gate 2 implementation boundary

The Python SDK has strict per-instance profiles with secret references, a shared
bounded HTTP reader and a plugin page port exercised by incompatible offset and
cursor fixture APIs. At gate 2 these were conformance/read primitives. Gate 3 below adds durable
outbox/checkpoint coordination, ownership and ingress; a running real-vendor CMMS
service is still a later milestone. Authentication currently accepts injected headers/bearer references;
vendor session renewal is not implemented. DNS resolution still depends on the
OS resolver, so socket deadlines are not a hard process shutdown guarantee.
See `connectors/python/README.md` for limits and the exact test command.

## Gate 3 implementation

Optional loopback authenticated ingress in the existing `run` process submits
through a separate bounded queue to the sole raw WAL writer. Code 13 seals exact
business observations; a streamed, bounded dedupe index is rebuilt from retained
WAL records, never silently expired. Python outbox/checkpoint transactions and
local single-owner locking coordinate full-page delivery and restart. This is
transport recovery state, not an alternate authoritative journal.

See [durable ingress](../business-durable-ingress.md) for the policy, limits,
receipt protocol, refusal/recovery semantics and executable loopback rehearsal.
Real openMAINT access, scheduled worker activation, reviewed links, business
Kyubi Host projection and connector-specific Operate health are not implied.

## openMAINT candidate preparation

A separate Python vendor package now supplies a pinned CMDBuild 4.0 REST v3
card reader using the shared services. Its tests use synthetic fixtures only.
No real instance is available; gate 4 is still pending live API qualification,
actual resource/workflow discovery and permissions. API v4 is not silently
assumed compatible. ADR 0030 records unified business TUI and audited actions.
