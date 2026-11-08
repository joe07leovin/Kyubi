# PASS-YYYY-MM-DD-NNN — Outcome title

Status: Draft

## Story and parent acceptance

As [operator/developer], I need [observable outcome], so [benefit].

- User request and normal CLI/TUI/tool entry point:
- Separate technical design link (with backlink), design status and ADR matrix:
- Parent task/roadmap link and requirement IDs:
- Complete parent acceptance reference; criteria covered here and carried forward:
- Applicable configuration/plug-and-play contracts and ADRs:

## Baseline evidence and scope

- Branch / HEAD / verified private origin:
- Existing edits/user files to preserve:
- Reproduction steps, exact failure/current behavior and evidence locations:
- In scope / expected files or components:
- Non-goals / explicitly deferred decisions:

Before implementation: the linked design must be presented for discussion and
explicitly approved, applicable ADRs read/mapped and material conflicts/decisions
resolved. Ready is not approval; use Awaiting approval until approval is recorded. Keep technical
detail in that separate design; summarize responsibilities below rather than
copying it. At closure, update its as-built conformance and evidence links.

## Design discussion and approval

- Presented design path/revision and discussion message/date:
- Status: Awaiting approval / Approved (do not infer from Ready or generic continue):
- Explicit approver, date and exact approval message/reference:
- Approved design revision and scope; unresolved discussion items:
- Material changes requiring renewed approval; latest approval evidence:

## Ownership, reuse and variation

- Domain/application ports and shared capabilities:
- Shared infrastructure implementation versus adapter rules:
- Composition wiring and presentation responsibilities:
- Existing mechanisms found with rg; what is reused and why:
- Protocol/vendor/language/UI/OS/storage/cloud variation:
- Materially different existing/actual consumers supporting any new shared claim:

## Configuration, safety and resources

- Affected tunables: name, meaning/unit, default asset, range, owner, authority,
  file/TUI path, secret treatment and activation boundary; or valid N/A reason:
- Remaining literals classified as policy, immutable format/protocol/math,
  structural arithmetic or test-only fixture; unresolved production policy:
- Compatibility/migration, WAL/receipts, approvals, ownership and readback:
- Credentials/trust, partial/uncertain outcomes, retry and concurrent/stale edits:
- Memory/queue/disk growth, timeouts, cancellation, restart and recovery:
- Disposable write/failure fixture boundary; preserved user state:
- TUI loading/empty/success/validation/error states and structured presentation:

## Acceptance criteria fixed before implementation

Replace placeholders with observable behavior; do not use “code added” or
“tests pass” as the sole acceptance criterion. Add rows for every applicable
requirement, including invalid/missing/corrupt input, stale/duplicate requests,
reopen/restart, actual consumer behavior and preserved active state on failure.

| ID | Given / when / then | Normal workflow or focused check | Required evidence | Result |
|---|---|---|---|---|
| AC01 | [observable requested outcome] | [actual entry point/steps] | [visible behavior/sealed or independent readback] | Pending |
| AC02 | [relevant failure/compatibility behavior] | [disposable regression workflow] | [refusal/preserved state/recovery evidence] | Pending |

## Smallest sufficient verification gate

- Affected crates/components and relevant consumers:
- Focused regression tests and original workflow recheck:
- fmt and affected all-target Clippy commands (code changes):
- Native/platform checks and justification; qualification explicitly not claimed:
- Documentation-only checks, when applicable; runtime gates N/A reason:
- Any broader crate/consumer/platform test expansion and the concrete trigger:
- Full-workspace/ignored-test authorization, if explicitly supplied; otherwise none:

Use pinned Rust in PowerShell, the existing target directory,
`CARGO_INCREMENTAL=0`, `CARGO_BUILD_JOBS=2`, `KYUBI_SKIP_DOCKER_TESTS=1`.
Run tests with logged output and a tracked background process/session. Record
commands, exit status and results; do not repeat passed gates without a new cause.

## Scope changes and execution evidence

| Finding/date | Necessary scope/AC change before dependent edits | Gate impact / authorization if required |
|---|---|---|
| None at start | — | — |

Record test results/logs, failures and diagnoses here. Do not put credentials or
sensitive payloads in the story. Mark unselected optional fixtures unqualified.

## Closure and review gates

Record PASS / NOT APPLICABLE with reason / BLOCKED for each rules.md gate:
scope/ownership; agnosticism/coupling; configuration; adapter extensibility;
reuse; operator/TUI outcome; safety/compatibility; security/resource bounds;
verification; documentation/delivery. Attach criterion-by-criterion evidence.

- Acceptance results and remaining parent work:
- Original workflow recheck and actual platform/hardware limits:
- Commit / private push / meaningful tag if warranted:
- Status and any actual block/delivery pending reason:

Do not set Done with unfinished required criteria. A supporting commit does not
close the parent operator workflow. A story cannot waive the complete rules.md
configuration or plug-and-play acceptance contracts.
