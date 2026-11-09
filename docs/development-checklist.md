# Development pass checklist

Read this and [rules.md](../rules.md) at the start of every pass. Before
implementation edits, create or resume a [pass story](stories/README.md) using
[the template](stories/TEMPLATE.md). Record results there; this is a reusable
checklist, not a new milestone backlog. Failed required items block completion.
These are review instructions, not claims of an automated hook or CI gate.

## Before editing — fix the contract and smallest gate

- [ ] Verify main, HEAD, private joe07leovin/Kyubi origin and working tree; read
  applicable AGENTS/CLAUDE/INDEX instructions, Windows guidance and relevant ADRs.
  Preserve user edits, credentials, mappings, checkpoints and WAL state.
- [ ] Write the story's outcome, actual entry point, reproduced/current evidence,
  scope/non-goals and strict numbered acceptance criteria before implementation.
  Link the complete parent roadmap/acceptance; never silently shrink that outcome.
- [ ] Create the separate [technical design](designs/README.md), linked both ways
  with the story. Read applicable ADRs/amendments and map constraints to the
  proposed implementation, alternatives, trade-offs, risks and each story AC.
  Resolve material ADR conflicts/gaps and any required decisions before dependent
  edits; link a new/amended ADR when needed, otherwise explain why none is needed.
  Story Ready requires design Ready. A concise documentation design is still required.
- [ ] Include a subject-specific explanatory diagram in every technical document
  under the [diagram contract](../rules.md#technical-documentation-diagram-contract),
  including this pass's design before Ready. Label components, relationships,
  ownership and current/planned scope; no diagram N/A or placeholder substitution.
- [ ] Map each criterion to observable behavior and required evidence. Include
  invalid/missing/corrupt input, stale/duplicate/concurrent requests, actual
  consumers, activation/reopen/recovery and preserved active state where affected.
- [ ] Identify ownership and dependency direction: domain/application ports in
  core; shared filesystem/SQL/HTTP/security implementations in infrastructure;
  protocol/vendor rules in adapters; composition registers/wires; UI presents.
- [ ] Check variation across protocol, vendor, plugin language, UI, OS, storage
  and cloud. Shared code needs no vendor/identity switch when an adapter changes.
- [ ] Use rg to find existing durability, retry, certificate, supervision and
  lifecycle mechanisms. Reuse them; do not add another service/store/framework
  just to relocate policy. Evidence of an actual boundary mistake requires a
  scoped correction, not another copy or an unrelated refactor.
- [ ] For a new shared-capability claim, identify two materially different actual
  consumers and evidence; existing proven consumers count. A narrow adapter fix
  need not build a new protocol. Do not claim sharing from a trait or fixture alone.
- [ ] Declare affected tunables: name, meaning/unit, default asset, range, owner,
  secret treatment, revision authority, file/web paths and activation. Capture a
  validated snapshot; no hot-path SQL/file lookup or silent fallback.
- [ ] Classify remaining literals as policy, immutable protocol/format/math,
  structural arithmetic or test-only fixtures. Renaming a tunable to a constant
  is not configuration closure. No unsupported repository-wide zero-literal claim.
- [ ] Choose the smallest sufficient regression/workflow gate and qualification
  scope in the story. Set Ready for discussion; present the technical design
  revision/diagram, scope, alternatives, ADR fit, risks and acceptance to the user.
- [ ] Mark Awaiting approval; record explicit approver/date/message, design revision
  and approved scope in story/design before development. Follow the
  [approval gate](../rules.md#technical-design-discussion-and-approval-gate);
  generic continuation, silence or blanket access is not design approval.
- [ ] Return material scope/design/ADR/safety/acceptance changes for discussion and
  renewed approval before dependent work; no repeated approval for routine steps
  inside the already approved design.

## During implementation — boundaries, safety and usability

- [ ] Keep the linked technical design and ADR/AC mapping current before material
  implementation changes; record as-built conformance and deviations at closure.
- [ ] Keep to the story. Record necessary scope/AC/gate changes and their evidence
  before dependent edits. Preserve required acceptance; track unrelated findings
  in the existing parent backlog rather than expanding this pass automatically.
- [ ] Preserve existing data/formats/callers, sole WAL writer, seal-before-receipt,
  separate approval, expiry, command ownership and independent readback. Keep
  uncertain outcomes visible and reconcile before retrying; never silently retry
  a possibly dispatched write or auto-trust certificates.
- [ ] Review memory/queue/disk growth, limits, credentials, concurrency, failure,
  cancellation, stale/duplicate requests and restart/recovery where affected.
  Use disposable fixtures for writes and failure tests; keep secrets out of logs.
- [ ] Include consistent web states and structured presentation in the same pass:
  loading, empty, success, validation, failure, clear focus/actions and honest
  activation. No raw JSON in normal operator flows; explicit diagnostics/export
  are separate. State which keyboard/backend/render/manual checks were performed.

## Scoped testing ladder — expand for evidence, not ceremony

| Trigger | Smallest sufficient scope | Command shape |
|---|---|---|
| While editing | Regression tests touching changed behavior | `cargo test --locked -p <crate> <filter>` |
| Component behavior ready | Relevant unit/integration and failure cases | `cargo test --locked -p <crate> --test <test> <filter>` or relevant `--lib <filter>` |
| Pass ready | Story's original workflow, focused tests, fmt and affected all-target Clippy | `cargo fmt --all --check`; `cargo clippy --locked -p <a> -p <b> --all-targets -- -D warnings` |
| Shared contract/encoding/WAL changed | Relevant compatibility and workflow tests in affected consumers | Add consumer `-p`/test targets and record why; no automatic whole-crate/workspace sweep |
| Relevant platform behavior changed | Named scoped platform suite, with justification | `tools/test-linux.ps1 -Suite <scope>`; this is not a full-workspace gate |
| Broader crate suite or affected all-target tests needed | Only when interaction/failure/coverage evidence requires it | Record the trigger for `--lib` or test `--all-targets` expansion |
| Milestone/release qualification | Explicitly authorized full-workspace or ignored tests and required platform/hardware gates | Milestone status alone is not permission for a full-workspace/ignored run |

- [ ] Use pinned Rust in PowerShell; reuse the existing single Cargo target directory.
  Set `CARGO_INCREMENTAL=0`, `CARGO_BUILD_JOBS=2`, `KYUBI_SKIP_DOCKER_TESTS=1`.
- [ ] Run tests in the background with logs and a tracked process/session. Inspect
  exit status and results. Serialize heavy native/container builds when resource
  contention warrants it; do not leave competing unnecessary Cargo runs queued.
- [ ] Diagnose a failed check before retrying. After a pass, repeat/widen checks only
  for a new change, failure or unresolved concern, and record that reason.
- [ ] Recheck the original normal web/CLI workflow and actual consumer, not only
  isolated controllers, stored values or a new fixture. Unselected optional/live
  tests are not qualification; functional checks do not establish soak/hardware.
- [ ] Documentation-only pass: validate content, local links, coverage, whitespace
  and staged scope. Mark runtime/code gates N/A with reason; do not run Cargo or
  Docker merely to complete a documentation checklist.

## Before commit — evidence, delivery and continuity

- [ ] Every story criterion has VERIFIED evidence or a valid NOT APPLICABLE reason.
  Required UNFINISHED/BLOCKED items prevent a completion claim; they cannot be
  relabelled N/A because their operator flow is missing.
- [ ] Record each rules.md gate PASS / NOT APPLICABLE with reason / BLOCKED:
  scope, coupling, configuration, extensibility, reuse, UX, safety, security/
  resources, verification and documentation/delivery. Keep parent gaps visible.
- [ ] Review technical diagrams against actual behavior/as-built contracts and
  record structure/render evidence and outstanding older-document coverage honestly.
- [ ] Review the final diff for unintended changes, coupling, literals, encoding
  damage, secret leakage and backward compatibility. Documentation matches behavior.
- [ ] Stage only this coherent pass's files; make its commit and verified private
  push after gates pass. Meaningful tags qualify only the actual completed scope.
  If access blocks delivery, record the local commit and delivery-pending status.
- [ ] Report outcome, evidence, commit/tag and material unverified scope briefly.
  Do not call a supporting slice the completed parent workflow. Continue the next
  already-authorized item by preparing/presenting its design; wait for explicit
  design approval before development. No fictional background work.

Current interface authority: rules.md and ADR 0036. Web is primary; CLI is for
administration/recovery; legacy TUI feature development is frozen. Do not build
new web functionality twice or require new TUI screens for completion.

```mermaid
flowchart LR
    RULES["Current rules and approved story/design"] --> BUILD["Port web UI over existing Rust actions"]
    BUILD --> CHECK["Scoped tests and real operator workflow"]
    CHECK --> DELIVER["Evidence, commit and private delivery"]
```

The arrows describe contributor work; they do not introduce a runtime pipeline.
Diagram structure checked; rendered preview not inspected.
