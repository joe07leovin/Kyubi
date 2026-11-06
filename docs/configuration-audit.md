# Configuration and coupling audit

Baseline: `01a214d`, 2026-11-05. This is a repository-wide source inventory plus
tracing of configuration/setup, activation, business delivery and presentation
paths. It is not a claim that every line has been manually reviewed or that
memory, security, all numeric literals and all deployments have been qualified.

## Findings and order

| Priority | Evidence | Required change and acceptance |
|---|---|---|
| Before extending setup | `kyubi-bin/src/workspace_ui.rs` registers only OPC UA; all shared setup callbacks convert to its draft. `business_preview.rs` launches a fixed openMAINT Python module. | Register adapter-owned handlers behind one host contract; keep generic settings/review/progress UI. An independent HTTP/JSON connection must test, activate, reopen, collect and seal without OPC UA fields or Python as a requirement. A registration alone is not completion. |
| Business presentation ownership | `kyubi-bin/src/inspect.rs` branches on `cmdbuild.process.CorrectiveMaint` and assumes Number/status/subject field names. `kyubi-tui/src/business_catalog.rs` retains only compact metadata and renders IDs/status; the selected panel discards captured business fields. | Replace vendor projection in composition with source-declared/reviewed display metadata. Fetch selected structured detail lazily through the read port, rather than caching every full payload in the bounded catalogue. Test unrelated business shapes, custom/nested fields, long values, loading/errors, scrolling and scoped relationships. No invented health or inferred asset links. |
| Before adding another persistence authority | `mapping_commit.rs`, `mapping_bundle.rs`, `workspace.rs` already bind config/mapping/collection revisions, stale edits, ownership and recovery. | Introduce a configuration repository port around the existing revision transaction, then qualify database migration. Do not let SQLite and the bundle pointer independently claim an active revision. Preserve exact old bytes and interrupted imports. |
| Deployment tuning | `run.rs` queue/backfill capacities and timers; `workspace_ui.rs` browse deadline/shutdown timeout; `run_alarms.rs` buffering/collapse timers; `run_business.rs` policy limits and queue capacity. | Group into validated runtime policies, with explicit effective values and documented shipped defaults. Pass settings into owners; never read a global DB from core or every hot-path iteration. Test bounds and unchanged legacy behavior. |
| Inconsistent freshness | `operations.rs` has a five-second threshold, repeated in `kyubi-tui/src/operate.rs`; terminal polling/refresh timing lives in `run.rs`. | One freshness policy and timestamp basis, shared by backend and presentation. Exercise fresh/stale/disconnected/unknown, not just colours. |
| Bounded but fixed business search | `inspect.rs` in-memory index capacity and `business_catalog.rs` catalogue capacity; WAL-derived index is rebuilt and has explicit saturation. | Make budgets explicit; separately design a rebuildable persistent query index bound to WAL identity/head. Do not confuse it with the authoritative WAL, a configuration DB, or a completeness guarantee. |
| Partial theme configuration | `config/tui.toml` and `theme.rs` expose activity colours/branding, but ANSI palette and layout dimensions still live in code. | Shared semantic theme and responsive layout policy. Keep structural geometry in components where appropriate; move user-tunable presentation into settings. Preserve no-colour/ASCII readability. |
| Trust configuration | Shared `kyubi-security` now owns lifecycle; OPC UA profile owns leaf/URI rules, HTTPS owns CA rules. Setup lifetime/read limits are bundled in `opcua-setup.toml`. | Host-supplied effective security policy, adapter-specific constraints, reviewed trust actions. Do not reinterpret trust merely by changing UI settings. |
| Documented unfinished host migration | `native-delivery-recovery.md`, `plugin_host.rs`, `http_read.rs`, `receipt.rs` provided primitives but no native persistent page owner/delivery composition at baseline. Native v1 storage is now added in ADR 0032; composition remains open. | Preserve Python outbox/checkpoint state and exact retained payloads while adding native recovery. A test GET or saved wizard form must not be advertised as a running business connection. |

Paths above are relative to `crates/` unless otherwise stated. Searches covered
Rust sources, configuration assets, Python connectors, tooling and workflow
definitions. Numeric search matches also include tests and structural arithmetic;
counts alone are not defect counts. Follow-up reviews must classify each match.

## Configuration authority and ownership

Target: a local transactional configuration repository, with SQLite as the
candidate embedded adapter. No central DB/service is needed to operate offline.
The interface exposes immutable revisions, expected-revision updates, validation,
review and activation provenance. Nexo later submits candidates through the same
application contract; the local runtime rechecks policy and records actual
activation. Desired, reviewed, stored and active are distinct states.

TOML/JSON remain versioned import/export/bootstrap formats. Missing optional
theme settings may use documented bundled defaults; invalid supplied settings
must fail visibly. There must be no silent fallback from a failed database to
old files, no second authority and no unreviewed activation. File compatibility
remains until migration/recovery tests establish a safe cutover.

Domain/application code consumes validated typed snapshots, not SQL, paths or
global configuration lookups. The repository adapter owns transactions, storage
placement, schema migration and concurrency. Secrets remain protected references;
do not duplicate secret values in revision history. The existing audit WAL stays
authoritative for evidence; the configuration database does not replace it.

Database acceptance: two writers from the same base yield one accepted revision
and one stale-edit rejection; crash before/after publication yields one coherent
revision; reopen preserves identity, pending approvals and references; failed
activation retains the prior running configuration. Exercise disposable files on
Windows and Linux before changing the active store.

## What should stay in code

Versioned wire codes, hash sizes, frame layouts, mathematical identities, safe
index arithmetic and test fixtures are not deployment settings. Keep those as
named constants/types in the owning protocol or domain component. Moving them
into a mutable DB would weaken interoperability and reproducibility. Safety
ceilings may remain fixed, with configurable budgets constrained beneath them.

## Implemented numeric policy remediation (2026-11-05)

[ADR 0033](adr/0033-local-runtime-policy.md) and the
[settings workflow](runtime-settings.md) implement the runtime queue/timer/byte
budgets, shared freshness, UI polling/history/catalogue capacities, inspect index
capacity and shared certificate preparation limits identified above. F1 Ctrl+G
and CLI use the same validated, revision-checked action. SQL stays in the local
repository adapter, outside core/UI/hot paths. Existing mapping/connection
formats remain authoritative for their own data; no silent fallback is added.

Scope still open: generic connection wizard, scheduled business host composition,
Business relationships/catalogue UX, persistent WAL query indexing and remaining
adapter-specific deployment settings. These are separate roadmap deliverables,
not reasons to claim every numeric match should move into a database. This is
not an exhaustive manual security/memory audit or a compliance certification.

Review gates: scope/ownership PASS (private main, user local-demo excluded);
agnosticism/reuse PASS (core port, SQLite adapter, CLI and TUI consumers);
operator/TUI PASS (load/edit/review/save/error/reopen controller and backend
fixtures); safety PASS (CAS, immutable history, restart distinction, old file
bytes preserved); resource/security PASS (validated ceilings, bounded history,
protected file, no secrets); verification evidence is recorded with the commit.
Platform/hardware and manual external-terminal qualification remain explicit
limits in the operator guide. Documentation/delivery requires the verified push.

## Carried-forward acceptance checklist: complete configuration requirement

This checklist belongs to roadmap milestone 1 and must not be replaced by a
smaller supporting-pass checklist. Current branch baseline: `3e9e439`.

- [ ] Classify repository production tunables across host, adapters, egress,
  storage, UI and supported plugin languages; retain unresolved matches explicitly.
- [ ] Every deployment tunable has an owned settings declaration, meaning/unit,
  default source, bounds, secret treatment, authority and activation behavior.
- [ ] Settings-file and TUI interfaces use the same schema, validation and update
  action; reviewed import/export cannot become a second live authority.
- [ ] Remove remaining scattered production tuning defaults from their owners,
  preserving callers and existing configuration/data/history.
- [ ] Non-default file/TUI values reach real consumers; verify restart/reopen,
  stale edits, invalid/unknown/missing/corrupt input, failed activation and recovery.
- [ ] Exercise the normal native CLI/TUI event loop and appropriate portable gates;
  retain precise platform qualification limits.
- [ ] Update operator documentation, commit/push verified changes; only close the
  milestone after all the above are satisfied.

Ownership: core validates snapshots and repository CAS; kyubi-config owns the
local storage/document adapter; CLI/TUI share the update action; component owners
consume injected values. Adapter-specific policies stay in adapters. No new
service, second store, device/wire protocol change or WAL/outbox format migration
is authorized by this configuration work. Settings-schema extensions require
explicit compatibility evidence below; existing revision authority/history remains intact.

### Expanded production inventory and unresolved owners

The current literal/default search covers Rust production source and Python
connector defaults; it is a candidate inventory, not proof that every numeric
expression is a tunable or that every tunable has been migrated. In-source test
modules, integration fixtures and fault-injection support are excluded from
production claims. These unresolved groups remain on the checklist above:

| Owner / evidence | Classification and remaining work |
|---|---|
| `kyubi-bin/src/run_backfill.rs` | Recovery host policy implemented for rescan/settle, queued jobs, recent dedupe capacity, read slack, timestamp probing and live-load threshold; verified in scoped native tests and config/TUI Linux checks. Core planner and adapter history policies below remain separate unfinished items. |
| `kyubi-bin/src/run.rs` | UNFINISHED: slow-append warning threshold and startup lookup/window budgets still need classification/declarations beyond the already injected queue/timer policies. |
| `kyubi-core/src/backfill.rs` | UNFINISHED: planner age/skew/chunk and dedupe defaults are operating values, not wire constants. Preserve explicit existing caller overrides. |
| `kyubi-connectors/src/opcua/config.rs` | UNFINISHED: device timing/reconnect/browse defaults have existing channel-file overrides but code-owned defaults; TUI declaration coverage is incomplete. Queue sizing margin/floor and keepalive policy also need classification/ownership review. |
| `kyubi-connectors/src/opcua/{source,backfill,subscription,history_support,browse,certificate}.rs` | UNFINISHED: internal handoff limits, request grouping, emitted-history capacity, certificate check/warning timing and browse traversal budgets need adapter declarations/injection. Keep actual node IDs, epoch conversion and policy codes fixed. |
| `kyubi-bin/src/{run_weft,weft_config}.rs`, `kyubi-mqtt/src/{builder,publisher,transport}.rs` | UNFINISHED: reconnect/drain/poll timing and builder defaults must use declared publishing settings; preserve existing overrides and shutdown bounds. MQTT assigned ports and binary discriminants are protocol definitions. |
| `kyubi-wal/src/{config,read}.rs` | UNFINISHED: write/batch/index/reader-buffer defaults and replay queue budgets. Qualify old-log reads/recovery before changing bounds; never reinterpret existing bytes as corrupt after lowering a new deployment budget. |
| `kyubi-gateway/src/runtime.rs` | UNFINISHED: runtime queues, reconnect, health/readback polling and shutdown timing. Approval/expiry/rate-policy fields already exposed must retain separate authority and safety. One-second rate-unit arithmetic is not an adjustable interval by itself. |
| `kyubi-ingest-json/src/server.rs`, Python `kyubi_connector/{http,ingress}.py` | UNFINISHED: server request deadline and connector/default ingress timing. Existing Python profile limits must remain compatible. Zero SQLite busy timeout is deliberate fail-fast ownership behavior, not an unbounded retry policy. |
| `kyubi-bin/src/{log_view,style,main,ontology_proposals}.rs` | UNFINISHED: follow/render intervals, default row counts/name widths, stale temporary-directory age and example counts require owned operator/display settings. |
| `kyubi-mapping-xlsx/src/lib.rs` and TUI theme assets | UNFINISHED: workbook presentation defaults/spare rows need owned asset configuration. Spreadsheet coordinates and component geometry are structural unless explicitly made operator settings. |
| Single-result worker channels in bin/TUI | STRUCTURAL: one outstanding request/result per owned worker; capacity one encodes that concurrency contract. Changing it requires lifecycle changes, not a cosmetic tuning field. |
| WAL framing/manifest/names, protocol mappings, serialization magic/version/hash codes | FORMAT/PROTOCOL: retain named definitions and backward compatibility. Document bounds that form a versioned contract; do not reclassify operational defaults as format bounds. |
| Numeric bounds in `ConfigurationPolicy::validate` | REVIEW REQUIRED: they are explicit implementation admission limits; their invariants need documenting before any repository-wide no-magic-number claim. |

Adapter settings must remain adapter-owned. Finishing their common file/TUI
access depends on the shared declaration/wizard boundary from the adapter
milestone. Do not inject protocol-specific fields into the shared runtime policy
just to make this inventory appear closed. The installed-package acceptance
checklist still applies when that host boundary is implemented.

### Supporting file-interface delivery

The current numeric policy schema now has explicit reviewed TOML export/import
and the existing F1 editor over one repository authority. This acceptance item
is verified for these policies, while the full checklist above remains open for
adapter/egress/storage and other unresolved owners. CLI/TUI reuse the existing
repository update, rather than a new store or lifecycle service. See the native
workflow evidence in runtime-settings.md. No new adapter-host claim is made by
this supporting change; its package-installation gates remain unfinished.

### Active recovery-policy pass acceptance

This pass addresses the existing host recovery owner within the same complete
configuration checklist; it does not close adapter, WAL or publishing groups.
Expose rescan/settle, job queue, recent dedupe cache, read slack, timestamp-probe
scan and live-load threshold through an owned recovery snapshot. Preserve old
revision bytes/digests/history with an explicit frozen v1 compatibility definition,
not fallback to today's defaults. File/TUI must show/edit these fields and the
running recovery owners must receive them. Keep restart-required activation,
source scope, dedupe, WAL and supported callers intact. Exercise old-store and
old-file compatibility, stale edits, changed runtime identity, bounded cache/load
behavior and native file/TUI reopen. No new adapter/protocol dispatch is added.

### Recovery-policy acceptance evidence (2026-11-06)

- VERIFIED: seven host recovery tunables are declared in the owned defaults,
  validated in core, injected once and editable through file and existing F1 UI.
  Unit/range/activation/owner and non-secret treatment are in runtime-settings.md.
- VERIFIED: a frozen historical v1 policy record protects every old numeric
  field and recovery default. Reads retain original bytes/hash; edits append a
  child. Current defaults cannot repair or reinterpret corrupt stored data.
- VERIFIED: strict legacy/current duplicate rejection; v1 document upgrade;
  missing-v2 rejection; stale edits; recovery changes affect runtime identity.
- VERIFIED: cache eviction still resolves duplicates through verified WAL; the
  configurable live-load gate always pauses at full capacity; full job queues
  remain cancellable. Paused-clock regressions exercise both settle/rescan
  interval orderings through the production scheduler.
- VERIFIED: actual native file review/import and F1 load/edit/review/save/normal
  exit plus CLI reopen retained non-default values. User demo state is untouched.
- VERIFIED: pinned fmt, affected Clippy with warnings denied, focused native
  recovery/runtime/reload/settings/backend tests and 12 architecture checks.
  Final Linux amd64 config/TUI suite passed against the cached pinned toolchain
  with networking disabled. One transient cached-image lookup failure was
  diagnosed by inspecting the same image/context; the unchanged retry passed.
- BLOCKED: private-origin delivery currently times out at GitHub SSH/HTTPS.
  Changes are committed locally; a failed push must not be reported as delivered.
- UNFINISHED: the complete configuration checklist still includes planner,
  adapter, publishing, WAL, gateway and presentation owners listed above.
  Installed-package adapter hosting is still a separate unfinished requirement.
- UNVERIFIED: macOS/ARM/hardware/power-loss and production history-server behavior.
  The optional secured-setup fixture was not configured and is not counted as
  exercised live-collection evidence by this pass.

### Active planning-policy pass acceptance

Continue the same full checklist. Move the pure planner's horizon, skew allowance
and chunk duration into one owned defaults asset plus the existing file/TUI
snapshot. Generate legacy library Default values from that asset at build time
so core acquires no normal I/O/format dependency and supported callers remain.
Add an explicit planned-chunk budget; reject unsafe policy combinations and defer
an over-budget actual gap before allocating its chunk vector or issuing reads.
Keep the original gap pending, never forge a recovered/unsupported outcome.
Preserve stored v1/v2 bytes and semantics through strict frozen compatibility;
new complete files must not silently default omitted settings. Support zero skew
through generic validation-derived input metadata, not a field-name switch in UI.
Verify consumer behavior, file/TUI/reopen, cancellation/resource bounds and the
scoped platform/architecture gates; commit locally if GitHub remains unreachable.

### Planning-policy acceptance evidence (2026-11-06)

- VERIFIED: horizon, window skew, chunk duration and per-plan chunk budget have
  owned defaults, typed validation, shared file/TUI access and restart behavior.
  Core Default is generated from the same asset at build time; normal core
  dependencies remain free of file/database/format readers. Composition injects
  the captured policy into the existing recovery worker.
- VERIFIED: strict v1/v2 frozen decoding preserves old bytes/hash and non-default
  values. Current v3 files require complete groups; duplicate/unknown fields,
  stale edits and unsafe chunk combinations fail through shared validation.
- VERIFIED: a wide-gap regression refuses allocation before creating chunks;
  the adapter regression proves no history read or false recovery link. Original
  gaps remain pending without a permanent deferred-job allocation. Closure and
  unknown-support decisions remain unchanged. Protocol identity fixtures do not
  establish a second live adapter or plug-and-play hosting.
- VERIFIED: actual native CLI file import selected a one-day horizon and zero
  skew. F1 Ctrl+G loaded, reviewed/saved 250 then zero, and exited normally.
  CLI reopen retained the revision; an unsafe 1 ms chunk requested 86400000
  chunks against 10000 and was rejected without changing the head. The TUI was
  reopened to inspect the persisted settings. Only disposable state was used.
- VERIFIED: pinned native fmt, affected all-target Clippy with warnings denied,
  core planner, config, TUI, adapter recovery, bin settings/reload/recovery tests
  and 12 architecture checks. Linux amd64 config/TUI fmt/Clippy/tests passed in
  the pinned cached image offline. The additional core test gate needed an
  uncached existing dev dependency; with networking enabled it passed both the
  bounded-planner integration tests and focused pure backfill unit tests.
- DELIVERY: user explicitly permits local commits while GitHub is unreachable.
  Pending pushes remain pending; this does not block the next local pass.
- UNFINISHED: the complete checklist remains open. Dedupe fallback, adapter,
  publishing, WAL, gateway and presentation owners still require remediation.
  Installed-package hosting and real additional adapter workflows remain open.
- UNVERIFIED: macOS/ARM/hardware/power-loss and production history servers.
