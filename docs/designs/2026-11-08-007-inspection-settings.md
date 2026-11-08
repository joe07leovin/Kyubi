# DESIGN-PASS-2026-11-08-007 — Captured Inspect/read policy

Status: As-built verified for approved r1/r2; delivery evidence in story
Story: [PASS-2026-11-08-007](../stories/2026-11-08-007-inspection-settings.md).
Baseline: private main 55e338d. Author source review only; no independent approval.

## Discussion and approval

Design r1 presented and explained in the preceding discussion. User Joe Leovin
responded "ok continue" after the story scope and separate company-schema scope
were explained (2026-11-08). Approved scope: this Inspect/read settings design r1;
company schemas remain a separate item.
Material scope/ADR/acceptance/safety changes return for discussion and approval.

## Current evidence and ADR fit

| Source / decision | Concrete constraint and proposed conformance |
|---|---|
| [ADR 0033](../adr/0033-local-runtime-policy.md) | Existing SQLite desired authority, strict historical revisions, reviewed file/F1 CAS and captured snapshots. Extend existing policy; no second store, fallback or SQL in render/read hot paths. |
| [ADR 0028](../adr/0028-read-only-evidence-browser.md) | Bounded detached acknowledged reads, generation-tagged worker replies, exact chain links and explicit partial previews. Replace operating defaults with injected policy; preserve these invariants. |
| [ADR 0001](../adr/0001-hexagonal-architecture.md) | Pure core ports and inward dependencies. Add neutral values in core; configuration I/O stays in config, protocol handling untouched, composition passes snapshots. |
| [Full configuration contract](../../rules.md#non-negotiable-configuration-acceptance-contract) | File/F1 validation parity, non-default consumer proof, stale/reopen/invalid-state behavior and no partial closure claim. All story ACs apply. |

Conforming settings extension: amend 0033 with v6/frozen compatibility and 0028 with
configurable operating limits, without changing evidence semantics. No new top-level
architecture decision/service or new ADR number is proposed. Add real diagrams to
those edited technical docs and runtime-settings/audit docs under current rules.

## Proposed ownership and flow

Reuse [core policy](../../crates/kyubi-core/src/configuration.rs),
[owned defaults](../../config/host-defaults.toml),
[config codec](../../crates/kyubi-config/src/document.rs),
[workspace composition](../../crates/kyubi-bin/src/workspace_ui.rs),
[evidence backend](../../crates/kyubi-bin/src/inspect.rs),
[browser](../../crates/kyubi-tui/src/inspect.rs) and
[read formatter](../../crates/kyubi-bin/src/log_view.rs).

```mermaid
flowchart LR
    FILE["Reviewed TOML candidate"] --> ACTION["Existing shared validation / revision CAS"]
    F1["F1 Ctrl+G structured settings"] --> ACTION
    ACTION --> DB["Current configuration repository: desired revision"]
    DB --> SNAP["One validated inspection snapshot at entry"]
    SNAP --> UI["TUI: page validation, query input, labels"]
    SNAP --> BACK["Evidence backend: indexed and sequential budgets"]
    SNAP --> CLI["Read CLI: decode and presentation limits"]
    BACK --> WAL["Existing detached acknowledged WAL reader"]
    WAL --> PAGE["Original identities / typed refs; bounded display previews"]
    PAGE --> UI
    LEGACY["v1-v5 exact revision bytes"] --> FROZEN["Strict legacy decoding and frozen inspection defaults"]
    FROZEN --> SNAP
```

The graph is proposed wiring; existing file/F1/repository/reader paths already
exist. Saves update desired policy only. Existing TUI keeps its opening snapshot;
close/reopen activates its new limits. Each new CLI read captures current policy.
No collector/gateway restart or telemetry identity change is required for this
presentation-only group. UI states say reopen required, not runtime activated.

## Settings contract proposed for approval

New non-secret `inspection` group in the same ConfigurationPolicy/host asset.
Units are explicit; values are positive. Defaults preserve current output.

| Field | Default | Unit / consumer |
|---|---|---|
| page_records | 50 | records returned per F3/F4 page |
| scan_records | 500 | original records/index candidates examined per request |
| query_max_bytes | 256 | UTF-8 bytes accepted by both input and filter parser |
| detail_text_max_bytes | 1024 | UTF-8 bytes of rendered summary/detail value, at character boundaries |
| payload_hex_preview_bytes | 256 | original payload bytes represented in evidence hex preview |
| scalar_decode_max_bytes | 1024 | payload bytes admitted to display-oriented scalar/text decoding |
| opaque_hex_preview_bytes | 16 | original bytes in undecoded/opaque read preview |
| read_name_width | 60 | character padding cap for ordinary CLI name column; full names preserved |

Counts/widths are bounded by existing admission capacity and integer/display
representation, byte controls by existing admission capacity bounds; no new
arbitrary operating ceilings. Validate scan_records >= page_records and checked
hex expansion 2*payload_hex_preview_bytes <= detail_text_max_bytes, so displayed
labels cannot claim more payload than the detail budget retains. Reject overflow
and impossible values through the common validator. F1 single-field edits may
require adjusting the containing budget first; reviewed full-file imports allow
atomic coupled changes. No setting grants access or alters WAL frame limits.

The old numbers are operating defaults rather than immutable wire/format constants:
the browser port is in-process, not a versioned network/WAL encoding. Timestamp
units, hash widths, numeric-base 16/hex expansion, record codes and actual single-
outstanding-worker concurrency remain fixed definitions. This does not change
protocol-specific scalar type sizes or introduce vendor-name branches.

## Compatibility and implementation sequence

1. Add pure InspectionPolicy, validation, metadata/default generation and editable
   file/F1 fields using existing mechanisms. Do not edit user-owned settings.rs;
   reuse its effective/presentation snapshot entry helpers from callers.
2. Export settings document v6. Strictly freeze v5 layout and prior inspection
   behavior when decoding retained v1-v5 documents/DB revisions. Keep original
   bytes/hash/parents/custom values; never fill legacy data from future bootstrap
   defaults. Missing v6 group/fields fails; old binaries cannot read new revisions.
3. Pass the same captured values to F3/F4 backend/controller and CLI read formatter.
   Keep existing public constructors/filter parser usable via owned default wrappers;
   add explicit-policy entry methods. Retain compatibility PAGE_LIMIT/SCAN_LIMIT
   exports if callers need them, but remove runtime reliance on those fixed values.
   Update both indexed/sequential reads and TUI page guards/help/detail labels.
4. Scalar parsing remains existing code. Thread limits into its bounded preview/
   opaque formatting and ordinary name-width path; preserve explicit existing
   follow-width configuration and exact numeric/record output semantics.
5. Exercise tests and normal Windows operator paths, update source-backed diagrams/
   docs/evidence, then commit/push only approved scope after required gates pass.

## Safety, resources, UX and alternatives

Reads remain acknowledged-only, immutable and separate by raw/mapping/write chain.
References and identity metadata are never truncated to change navigation identity;
only presentation text is clipped. Existing index capacity/fallback and no-repair
behavior remain. Sparse filters advance cursors; changing page size must not skip
rows or restore stale worker results. Errors retain honestly labelled prior pages;
loading, empty, validation, stale and failure states stay structured and responsive.
No approval/action path is added to Inspect or Business in this pass.

Use checked arithmetic and bounded display work. Increasing limits increases CPU,
page memory and latency; settings do not promise a process cap below one existing
valid envelope. This is functional/resource-bound regression work, not soak or
physical-storage qualification. Existing vendor-specific business projection in
inspect.rs is a known separate coupling issue; this pass adds no vendor behavior
and does not certify that boundary as corrected.

Alternatives rejected: constants renamed as configuration (no operator control),
second store/live TOML fallback (competing authority), only backend knobs (UI would
reject pages/lie about limits), unrelated theme/vendor/index refactor (scope drift).

## Acceptance traceability and scoped gate

| Story AC | Designed consumer / required evidence |
|---|---|
| AC01 | Shared file/F1 schema and captured policy; actual save/review/reopen. |
| AC02 | Both evidence paths and TUI guards, sparse/index saturation boundaries; normal shell/backend paging. |
| AC03 | Filter parser/input, UTF-8 preview/hex/scalar limits and read column width; real read output and help/details. |
| AC04 | Strict v1-v5 fixtures/DB bytes/hash preservation and v6 invalid/stale/corrupt refusal. |
| AC05 | Desired-versus-active UI state, invalid save preserves prior revision, reopen and no hot-path SQL. |
| AC06 | Typed links/foreign logs, generation/cancellation, acknowledged read-only WAL and independent verify. |
| AC07 | Logged pinned fmt/affected all-target Clippy/focused tests, normal Windows CLI/TUI, docs and exact private delivery. |

Use the story's resource-limited PowerShell gate. Focus core policy/filter, config
history/documents, TUI settings/Inspect/shell, bin reader/backend and architecture
consumers; widen only for changed contracts. Linux scoped software checks follow
native verification; no full-workspace/ignored runs, actual PLC or business writes.
Approval covers preparation of the scoped checks, not claiming them already passed.

## Original r1 planning state (historical)

Planning only. Proposed wiring/schema/behavior above is not implemented. Source
inspection and local planning-document checks only; acceptance tests not run.
Approval evidence and implementation/as-built sections will be updated after actual
approval and work, without rewriting this proposal's history. Diagram structure
review is not graphical rendering. Full configuration closure and subsequent
adapter/business/CMMS/context/storage/Nexo milestones remain unfinished.

## Proposed revision r2 — required architecture gate remediation

**Original r2 proposal (approved in the execution record below).** The r1 changes were retained for review, not
committed/pushed as complete. Current architecture tests fail 2/12: config has a
normal WAL dependency and common OPC UA declares optional core/native-SDK
infrastructure despite a test assuming an unconditional types-only leaf. Both
manifests and architecture.rs are byte-identical to baseline HEAD 55e338d (git diff
--exit-code passed). No dependency or test allowlist was changed in r1.

Read-only diagnosis found config::workspace_snapshot::last_audit directly opening
WalReader, and read_verified calling it. Bin mapping_history and gateway config
consume these functions. Shared native SDK policy is already behind common's
native-sdk feature, used by read and write compositions; an address-only consumer
can opt out, but the current metadata assertion counts optional normal dependencies
as unconditional. Correcting these requires an explicit boundary decision, not a
silent test waiver. Proposed [ADR 0034](../adr/0034-audit-reader-and-sdk-boundaries.md)
amends the relevant historical assumptions.

### Smallest repair proposed for discussion

1. Move the existing acknowledged mapping-tail read mechanism into a read-only
   module of kyubi-wal, beside its reader. Reuse its manifest, frame/hash/ACKED and
   storage policy mechanisms; return existing core LogId/MappingChange data. Do not
   add a store, crate, lifecycle, retry engine, protocol parser or WAL format.
2. Let config workspace verification receive that audit result through a one-shot
   injected reader callback, invoked at the existing proof-read point.
   Bin and gateway wire the same reader into their existing capture path; config
   no longer imports or depends on kyubi-wal. Preserve validation order, snapshot/
   provenance checks, original errors, captured policy and failure-before-dispatch.
   Update all repository callers/tests. This deliberately changes an internal Rust
   call signature, not stored configuration or plugin/wire contracts.
3. Keep the default/address-only common crate free of the optional SDK. Replace
   the stale unconditional-leaf assertion with exact optional/feature checks and
   an isolated address-only dependency proof. Allow only the already declared core
   dependency under native-sdk; still forbid command/WAL/config/UI or peer-adapter
   dependencies. Preserve core purity and read-process exclusion of write ports.
4. Retain/strengthen the configuration allowlist (core + leaf filesystem), not
   widen it to accept WAL. Add/retain actual WAL audit corruption/foreign chain/
   missing/changed-head cases and both composition-consumer tests. Re-run the
   previously failing architecture gate plus focused affected-consumer checks.

```mermaid
flowchart LR
    WAL["WAL adapter: verified acknowledged audit-tail reader"] --> AUDIT["Existing core LogId / MappingChange evidence"]
    AUDIT --> ROOT["Bin / gateway composition supplies audit evidence"]
    ROOT --> CONFIG["Configuration infrastructure verifies bundle/provenance"]
    TYPES["OPC UA address-only default feature"] --> LEAF["Native types only; isolated dependency proof"]
    SDK["Explicit native-sdk feature"] --> HOST["Read / write adapters share bounded native SDK policy"]
    CONFIG --> GATE["Original strict dependency gates pass"]
    LEAF --> GATE
    HOST --> GATE
```

Acceptance additions for r2: no config->WAL dependency; no default address-only
client/runtime dependency; native-sdk never acquires command authority; same exact
bundle/audit/profile/data bytes and authorization digest survive; actual missing/
corrupt/foreign/pending evidence still refuses before native dispatch; all 12
architecture tests pass with meaningful guards. No blanket allowlist relaxation.

Gate after approval: affected core/config/WAL/common/bin/gateway all-target Clippy,
focused mapping-tail/config snapshot/bundle and gateway diagnostics/input tests,
address-only common build/dependency check, all architecture tests and existing r1
native consumer checks if affected. Widen the Linux scoped check only for code
actually changed. No ignored/full-workspace or real-device mutations.

Decision requested: approve this r2 prerequisite and proposed ADR 0034, or revise
the approach. R1 approval does not authorize the new boundary work. Until that
approval, r1 cannot close AC07 and no failing architecture gate is called passed.

## R2 approval and execution (2026-11-08)

Joe Leovin explicitly approved with "ok approved" in direct response to the r2
architecture repair explanation/approval request. Approved scope: design r2 and
ADR 0034; r1 Inspect/read work retained. No approval of unrelated roadmap work.
Implementation refinement before edits: preserve the existing bounded regular-file
read checks by placing that reusable mechanism in existing leaf kyubi-fs and
retaining config::input::read_bounded as a delegating compatibility entry. WAL and
config already depend on fs, so no new dependency/service or duplicate weaker
manifest reader is needed. Include fs input regressions in the scoped gate.

## Final as-built review

Implemented r1 eight-control inspection policy and r2 approved boundary repair.
Config now takes a one-shot MappingAudit reader callback, invoked at the original
proof boundary; the existing reader moved to WAL and returns existing core data.
Both composition consumers inject it. Shared bounded file admission moved to leaf
fs with config's delegating compatibility entry. This is the recorded reuse
refinement, not a new service/authority. SDK feature behavior did not change;
exact and isolated dependency guards now reflect accepted ADR 0034.

Native format/affected Clippy, 12 architecture guards, snapshot/input/corruption/
recovery and gateway tests pass. Actual native F1 keyboard/backend/reopen/stale
and CLI read/padding/unchanged WAL verification pass after r2. Linux Configuration
rerun passed; story contains exact logs and AC/gate mapping. No material deviation
beyond the pre-recorded fs reuse refinement. Author self-review only.

The CLI width control retains existing padding semantics and full source display
names; it does not truncate identities. Historical settings bytes/hashes and WAL
formats remain intact. Internal snapshot Rust call signatures changed only as
approved; repository callers/tests were migrated together. Full parent milestone,
physical platforms/soak and graphical Markdown rendering are not qualified here.
