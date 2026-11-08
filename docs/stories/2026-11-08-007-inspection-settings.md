# PASS-2026-11-08-007 — Inspect and CLI read operating settings

Status: Verified r1/r2; containing commit plus confirmed private delivery establishes Done

## Outcome and parent contract

As an operator, I need Inspect/read paging and preview budgets editable through
the settings file and F1, with the same validated values reaching their consumers.
Normal paths: kyubi settings export/review/import; kyubi open F1 Ctrl+G; F3 Inspect,
F4 Business; kyubi read. Design: [r1 technical design](../designs/2026-11-08-007-inspection-settings.md).
Parent: [accepted roadmap milestone 1](../delivery-roadmap.md#accepted-correction-order-2026-11-05),
[complete configuration acceptance](../configuration-audit.md#carried-forward-acceptance-checklist-complete-configuration-requirement),
[expanded owner inventory](../configuration-audit.md#expanded-pre-closure-literal-audit-and-supervisor-acceptance-2026-11-08),
and [rules](../../rules.md). All full configuration/plug-and-play criteria carry
forward; this pass closes only the named Inspect/read owner if evidence passes.

Baseline: private main 55e338dd1a0f136919c8a094095c6ada9b38c982;
ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Existing settings.rs modification
and untracked tools/local-demo.ps1 are user-owned and excluded. Root instructions,
checklist, Windows guide, ADRs 0028/0033 and affected source paths inspected.

Evidence: core inspect.rs fixes pages/scans at 50/500 and queries at 256 bytes.
Bin inspect.rs clips fields at 1024 bytes, previews 256 payload bytes and uses those
fixed page/scan values in indexed/sequential paths. TUI enforces the same constants
and hardcodes help labels. log_view.rs caps scalar preview at 1024 bytes, opaque
hex at 16 bytes and ordinary read name width at 60. Workspace UI currently injects
only index capacity into the evidence backend, not these display/read budgets.

## Scope, ownership and preservation

Proposed scope: one owned inspection settings group; existing core validation,
config revision/file compatibility, F1 editor, browser/read consumers and precise
labels; regression/workflow evidence; runtime settings/ADR/audit docs with diagrams.
No new settings authority/service/dependency, WAL/outbox/protocol encoding change,
index implementation, vendor projection rewrite, adapter hosting or CMMS execution.
Other configuration owners remain on the existing inventory, not a replacement list.

Core owns neutral typed policy/validation and evidence contracts; config owns strict
versioned codecs/repository; UI consumes captured values; presentation/read adapters
consume injected policy. Existing CLI/F1 update/CAS, detached reader, business index,
scalar decoder and worker lifecycle are reused. No new vendor/protocol switches.
Raw/mapping/write identities and typed links remain exact; truncation is presentation
only. No stored payload is edited. Policy is non-secret and captured at entry.

## Approval record

- Presented: design r1 linked and explained in the preceding story discussion.
- Approval: Joe Leovin, 2026-11-08, "ok continue" following explicit story-scope
  explanation and agreement to keep company schemas separate. Scope: design r1
  Inspect/read settings only; no company-schema implementation approval inferred.
- Changes affecting scope/ADR/safety/acceptance require renewed approval.

```mermaid
flowchart LR
    FILE["Reviewed settings file"] --> CAS["Existing settings validation and revision action"]
    F1["F1 settings editor"] --> CAS
    CAS --> DB["Existing desired-policy repository"]
    DB --> CAP["Capture at TUI open / CLI read start"]
    CAP --> TUI["F3/F4 paging, filters and preview labels"]
    CAP --> READ["Detached reader and CLI read formatting"]
```

## Strict acceptance

| ID | Required observable outcome | Verification | Result |
|---|---|---|---|
| AC01 | Eight declared controls have one default asset, units, bounds, authority and honest next-open/next-command activation. | Schema/docs and non-default file/F1 review/save/reopen. | VERIFIED for r1 |
| AC02 | Actual F3/F4 indexed and sequential reads consume configured page/scan limits; sparse filters advance without skipping/duplicates. | Disposable WAL with telemetry/business and linked records; normal shell/backend workflow. | VERIFIED for r1 |
| AC03 | Configured query/field/payload/scalar/hex/name-width limits affect actual output; labels match and Unicode remains valid. | UTF-8/control/multibyte/large payload cases; actual read CLI and TUI help/details. | VERIFIED for r1 |
| AC04 | v1-v5 documents/revisions retain exact original bytes/hashes/custom values and frozen historical behavior; new v6 is strict. | Historical fixtures/reopen/CAS plus missing/unknown/duplicate/invalid/corrupt/stale cases. | VERIFIED for r1 |
| AC05 | Invalid changes preserve old desired/active snapshot; already-open TUI does not pretend settings hot-applied. | Save/review failure and restart/reopen through normal event loop; previous page labelled on read failure. | VERIFIED for r1 |
| AC06 | Read-only boundaries, bounded workers/index, typed evidence refs and WAL contents remain intact, with no raw JSON in ordinary flows. | Cancellation/stale replies/foreign links/corruption tests and independent WAL verification. | VERIFIED for r1 |
| AC07 | Scoped fmt/Clippy/tests and original Windows workflow pass; docs diagrams and private delivery name remaining limits. | Logged focused gate and actual shell/CLI evidence; no broad milestone claim. | VERIFIED after approved r2 |

## Gate after approval

Pinned Rust 1.99.1 in PowerShell; one existing Cargo target, incremental off,
two jobs, KYUBI_SKIP_DOCKER_TESTS=1. Logged background jobs with exit results.
Fmt all; affected core/config/TUI/bin all-target Clippy -D warnings; focused policy,
historical document/repository, browser/read and F1/shell tests; relevant consumers
of changed constructors/port contracts and architecture regression. Scoped Linux
Configuration follow-up plus affected read/browser tests if native changes require
portable evidence; no ignored/full-workspace tests. No physical device required.
Disposable WAL/workspace only; no live writes or existing demo state changes.

## Planning evidence and closure state

Read-only investigation and story/design preparation only. Local links, diagram
structure, scope and approval state checked before presentation. No Cargo/Docker,
implementation edits or implementation commit. Runtime acceptance remains Pending.
Full configuration, installed adapters, native scheduled business, CMMS writes,
context/document/indexing, storage/release and Nexo remain in their accepted order.

### Gate refinement before execution

The separate gateway is also a consumer of ConfigurationPolicy/legacy decoding.
Widen the focused gate to gateway all-target Clippy and its configuration-input
regressions, to verify the shared schema extension does not change its settings
admission or authorization digest. No gateway production code or write behavior
is changed. This is the relevant-consumer widening already included in AC04/AC07,
not a new implementation feature or a full-workspace gate.

### Current verification and blocker

VERIFIED for r1: native fmt, affected all-target Clippy; five document tests;
six legacy revision tests including exact v5 bytes/hash/custom values; eight real
reader/index/preview tests; seven formatter tests; five TUI Inspect and eleven
shell tests; real Shell-key/Backend/CAS save/reopen/stale refusal; existing file
review/import/reopen/stale test with non-default inspection fields. Actual CLI
settings set/read changed opaque preview and independent verify output stayed
identical. Gateway Clippy plus six input/snapshot/diagnostic regressions pass.
Linux x86-64 Configuration suite passed unprivileged with Rust 1.99.1, log
TEMP/kyubi-certificate-check-9b760eda3f4a409bbfb32ebe89e5a363.log.

BLOCKED AC07/closure: architecture suite 10 passed, 2 failed. Config->WAL and
common's optional native-sdk/core declarations conflict with old assertions.
Confirmed those manifests and architecture.rs have no diff from baseline HEAD;
no test or production dependency was changed to waive the failures. Detailed
read-only diagnosis and concrete unapproved r2 repair are in the linked design,
with proposed ADR 0034. No r2 implementation or ADR approval is claimed.

Initial check found three missed clipping-policy arguments; corrected before
rerun. Clippy found unused private wrappers, default-field reassignment in test
fixtures and one needless conversion; corrected before passing final rerun.
Native integration linking was blocked by a running executable; user replied
"closed", and actual CLI verification then passed. No user process was killed.
Docker sandbox access required normal authorized escalation, not a disabled guard.

The entire configuration milestone remains unfinished; company schemas and later
roadmap items retain their existing scope. R1 changes remain uncommitted pending
the required gate repair/design approval. Only the compatibility asset is staged
for the Linux runner's tracked-source snapshot; user edits remain excluded.

Additional CLI alignment proof passed: actual settings set changed read_name_width
to 2, reduced short-name padding while retaining the established source display
name, and preserved identical independent WAL verify output. The first assertion
incorrectly expected the native URI instead of the existing CLI source display
name; corrected that test expectation without changing production output. Bin
all-target Clippy and fmt passed for the updated fixture; final CLI proof log is
TEMP/kyubi-inspection-cli-proof.log. No background jobs remain.

| Required gate | Current result |
|---|---|
| Scope/ownership | PASS: only approved r1 implementation and explicit unapproved r2 planning; existing settings.rs/local-demo.ps1 preserved. |
| Agnosticism/coupling | BLOCKED: two baseline dependency assertions fail; diagnosis/proposal recorded, not waived. |
| Configuration | PASS scoped eight-control owner: declarations/file/F1/captured consumers and frozen legacy tests; full parent inventory remains unfinished. |
| Adapter extensibility | N/A to this implementation: no adapter-host changes; original full acceptance remains. |
| Reuse | PASS scoped r1: existing repository, validation, reader, index and editor; no dependencies/services added. |
| Operator/TUI | PASS automated native Shell keys with real backend/CAS and actual CLI read/verify; new physical/manual-terminal qualification not claimed. |
| Safety/compatibility | PASS scoped r1: read-only WAL/head and typed links unchanged; v1-v5 byte/hash retention and gateway regressions pass. |
| Security/resources | PASS scoped bounds/cancellation/unknown/corrupt/stale behavior; no write capability, trust change or soak claim. |
| Verification | BLOCKED for complete pass: functional/native/Linux checks pass, architecture 10/12; no full-workspace/ignored tests. |
| Documentation/delivery | PENDING: docs/diagrams/links/whitespace checked; no feature commit or push while required gates fail. Proposed r2/ADR 0034 not approved. |

## R2 approval and execution (2026-11-08)

Joe Leovin explicitly approved with "ok approved" in direct response to the r2
architecture repair explanation/approval request. Approved scope: design r2 and
ADR 0034; r1 Inspect/read work retained. No approval of unrelated roadmap work.
Implementation refinement before edits: preserve the existing bounded regular-file
read checks by placing that reusable mechanism in existing leaf kyubi-fs and
retaining config::input::read_bounded as a delegating compatibility entry. WAL and
config already depend on fs, so no new dependency/service or duplicate weaker
manifest reader is needed. Include fs input regressions in the scoped gate.

## Final r2 closure and current gates (supersedes the pre-r2 blocked status)

VERIFIED r2: existing audit reading moved into kyubi-wal::mapping_audit; config
normal dependencies are core/fs only. A one-shot injected callback runs at the
original proof point, before provenance and final marker/pointer checks. Collector
and gateway are the two real consumers. Shared bounded regular-file reading moved
to leaf kyubi-fs; config's original public read_bounded entry delegates to it,
retaining exact validation and diagnostics. No duplicate parser/reader/store or
new dependency version. Existing snapshot call sites were updated as approved.

VERIFIED SDK guard: exact required/optional dependencies and native-sdk feature
members checked; isolated offline address-only dependency tree excludes client,
Tokio, core and write/application adapters. All 12 architecture tests now pass.
The configuration allowlist was not broadened. Native all-target Clippy passes
for affected fs/WAL/config/common/bin/gateway plus separate no-default common.
Fmt check passes. Logs: TEMP/kyubi-r2-{fmt,final-clippy,address-clippy,architecture}.log.

VERIFIED consumers/failures: four workspace-snapshot tests include actual damaged
WAL without mutation, missing evidence, foreign collector, pending input and an
import becoming pending inside the audit callback. Two shared input tests, five
bundle and seven commit/recovery tests pass. Six gateway input/verified-snapshot
and bounded-dispatch regressions pass. Final actual Shell-key F1 save/reopen/stale
and CLI settings/read/unchanged-verify workflows pass; detached reader rollover
regression passes. Logs: TEMP/kyubi-r2-{snapshot,input,bundle,commit,gateway,
f1-recheck,cli-recheck,reader}.log. Earlier unaffected r1 tests retained above.

VERIFIED Linux x86-64 Configuration rerun after r2, unprivileged Rust 1.99.1;
config/TUI Clippy/tests include the new snapshot callback/corruption cases. Log:
TEMP/kyubi-certificate-check-a5735b0b3e4d44ba8ba085018b6f4557.log.
This is scoped Linux software evidence, not ARM/macOS/hardware/soak/power-loss
qualification. No ignored or full-workspace tests ran. Graphical Markdown rendering
remains unverified; local diagram/links/whitespace checks establish document scope.

All AC01-AC07 are verified for this named eight-control owner and approved boundary
repair. Full configuration inventory, installed-package adapters, native scheduled
business, CMMS execution, company schemas and other parent milestones remain open.

| Required gate | Final result / evidence |
|---|---|
| Scope/ownership | PASS: verified private main; only approved r1/r2 files, user settings.rs/local-demo.ps1 excluded. |
| Agnosticism/coupling | PASS: config->WAL removed, core remains inward/pure, feature modes explicit; 12 meaningful guards pass. |
| Configuration | PASS scoped eight controls: owned defaults, units/bounds, same file/F1 CAS, captured actual consumers, frozen legacy revisions and honest activation. |
| Adapter extensibility | N/A to setup implementation: no installed-host change; full parent plug-and-play contract remains unfinished. |
| Reuse | PASS: existing WAL engine and regular-file admission reused by both real compositions; no parallel lifecycle, audit or storage engine. |
| Operator/TUI | PASS: real Shell keyboard/backend/CAS/reopen/stale and actual CLI preview/padding/independent WAL verification; existing render/controller tests pass. |
| Safety/compatibility | PASS: evidence formats/identities/hash domains, source read-only/write isolation, approval and uncertain outcomes unchanged; damaged audit refuses without repair. |
| Security/resources | PASS scoped bounds/regular-file/redaction/cancellation tests and no implicit trust/credential changes; no full resource soak or production-security claim. |
| Verification | PASS scoped native/portable and original workflow checks; prior failures diagnosed and corrected, no test waiver. |
| Documentation/delivery | PASS documents/diagrams/AC/source links and scope review. Containing commit/private push and scoped feature tag verified at delivery; no full milestone/release claim. |

Author self-review only. No background jobs retained. Delivery uses one scoped
commit and feature/inspection-settings-v1 tag; no user data/config history changed.
