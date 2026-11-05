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
