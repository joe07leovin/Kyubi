# Kyubi engineering rules

These are the standing rules for work in this repository. Read them before
planning, editing, reviewing or claiming completion. Follow the user's current
scope and explicit decisions; do not silently weaken these rules or treat a
roadmap as permission for unrelated changes.

## Mandatory workflow for every development pass

This applies to every developer, human or agent, and every bug fix, feature,
refactor, review or documentation pass. Reading these rules is the first step,
not something to do only when reminded. A pass is one coherent change with an
explicit user-visible outcome; it is not automatically a completed milestone.

### Before editing: establish the contract

- Read this file and applicable instructions; verify checkout/origin/status.
- State the requested outcome, current evidence, acceptance criteria and scope.
  Identify the actual CLI/TUI entry point and what must work after reopening.
- Identify ownership: shared domain/application capability, infrastructure,
  adapter-specific rule, composition registration, and presentation. Explain
  dependency direction and which existing ports/components will be reused.
- Perform the variation check: what changes for a different protocol, vendor,
  plugin language, UI, OS, storage location or cloud? Shared code must not need
  edits merely because a new adapter is added. Put actual differences behind
  declared capabilities/ports, not name checks or vendor conditionals.
- Identify compatibility, data/audit, security, resource and concurrency risks;
  choose the focused regression/workflow checks before implementing.

### During implementation: enforce boundaries and usability

- Implement common mechanisms in shared capabilities and protocol rules in
  adapters. Composition may register/wire concrete implementations; it must not
  become the home for reusable business logic or duplicate lifecycle engines.
- Reject new shared-layer protocol/vendor imports, identity-name checks,
  duplicated generic services, hardcoded endpoints/paths, platform assumptions
  and deployment-tuning literals. Use validated settings and injected ports.
- Check SOLID, cohesion, coupling and dependency direction in the actual diff.
  Calling a class generic or exposing a trait does not establish loose coupling.
- Include the shared TUI design, all relevant states, actionable errors and
  structured presentation in the same pass. Reuse the application action across
  interfaces; do not implement separate policy in a screen or transport handler.
- Preserve existing data/callers and safety guarantees. Exercise failure,
  cancellation, duplicate/stale/concurrent requests and recovery where affected.
- If evidence exposes a boundary mistake, correct it before making another copy.
  Do not defer architecture or usability debt merely to report a milestone done.

### Before committing: mandatory review gates

Review every item below against the final diff. Record PASS with concrete
evidence, NOT APPLICABLE with a reason, or BLOCKED with the remaining work in
the change's review/validation notes. Keep this proportionate; a short commit
body or task report is sufficient, and no new reporting service is required.

| Gate | Required evidence |
|---|---|
| Scope and ownership | Correct private checkout; only this pass's files; existing edits preserved. |
| Agnosticism and coupling | Shared capability/adapter/composition boundaries identified; dependencies point inward; another adapter does not require shared UI/domain/runtime edits. |
| Reuse | Existing mechanisms reused; no parallel implementation of durability, certificates, retries, policy or lifecycle. Claimed shared features work with two materially different consumers. |
| Operator outcome and TUI | Acceptance path works through its normal entry point; consistent design/states; no raw JSON in ordinary flows; reopen/activation/collection evidence where relevant. |
| Safety and compatibility | Existing formats/data/callers preserved; WAL, approvals, independent readback, ownership and ambiguous outcomes protected where affected. |
| Security and resource bounds | Secret handling, trust/encryption, memory/queue/disk growth, timeouts, concurrency and cancellation reviewed where affected. |
| Verification | Required scoped gates passed; regression and original-workflow evidence recorded; failures diagnosed and qualification gaps named. |
| Documentation and delivery | Documentation matches behavior; precise completion scope; one coherent commit, verified private push, meaningful tag if warranted. |

A failed or blocked required gate prevents calling the pass complete. Do not
mark agnosticism NOT APPLICABLE merely because only one adapter is currently
installed. A narrow adapter-only fix need not invent a second protocol, but
must not introduce shared coupling; a shared-capability claim needs the second
consumer proof. Documentation-only work still checks scope, architectural
accuracy and delivery, with code/UI/runtime gates explicitly inapplicable.

After a verified pass, continue the next already-authorized roadmap item without
routine approval. Never substitute completion of a supporting pass for completion
of the requested operator workflow.

## 1. Verify ownership and preserve work

- Before editing, confirm branch, HEAD, working tree and origin. Work only in
  private `joe07leovin/Kyubi`, on `main`, unless the user explicitly changes scope.
- Keep company repositories separate. Preserve existing local edits, credentials,
  demo state, mappings, checkpoints, pending outbox entries and WAL history.
- Read applicable AGENTS.md, CLAUDE.md, .claude/INDEX.md, this file,
  docs/windows.md and relevant ADRs where present. Resolve contradictions against
  the current user direction; explain material conflicts rather than guessing.
- Never stage somebody else's files. In particular, the existing untracked
  tools/local-demo.ps1 is user-owned until explicitly included in a task.

## 2. Agnostic architecture is mandatory

- Kyubi is the collector and local execution runtime. Kokonoe publishes sealed
  data. Nexo is the central coordination hub. Keep those responsibilities clear.
- Core domain/application contracts must be protocol-, vendor-, language-, UI-,
  operating-system-, storage-location- and cloud-provider-neutral.
- Use ports and adapters, dependency inversion, SOLID and composition. Keep
  protocol/vendor behavior in its adapter. Do not add vendor switches to shared
  runtime logic, TUI screens, domain models or configuration orchestration.
- Rust owns the shared runtime, lifecycle, budgets, supervision, transport
  infrastructure, secret references, delivery/checkpoints, authorization, command
  ownership and audit. Optional plugins can use Python, Java, C#, Rust or another
  language through a bounded, versioned contract.
- Keep configurable generic endpoints and specialized vendor plugins. Neither
  path may duplicate host durability, policy, supervision or approval machinery.
- A new adapter should declare its settings, capabilities, resources and supported
  actions through shared contracts, without requiring a new vendor-specific UI.
  Display unsupported or unknown capabilities honestly; do not pretend every
  endpoint supports discovery, pagination, revisions, writes or authentication.
- Separate common mechanisms from protocol rules before adding another copy.
  Certificate/key lifecycle, protected storage, inspection, expiry and review
  evidence are shared capabilities. Adapters supply identity requirements, trust
  models, algorithms, handshake/validation rules and placement conventions.
- Prove a claimed shared capability through at least two materially different
  consumers. For the current security extraction, preserve OPC UA behavior and
  prove reuse with HTTPS. One adapter plus generic-looking interfaces is not
  evidence that the shared capability is complete.
- Use patterns to address demonstrated boundaries and variation. Avoid speculative
  services, generic frameworks, unnecessary dependencies and unrelated refactors.

## 3. Deliver usable workflows

- Begin with the operator's actual entry point and expected outcome. Trace the
  normal CLI/TUI path before changing underlying components.
- Connection setup means choose adapter, enter settings, prepare credentials/
  trust, test, discover or declare resources, select data, review and activate.
  Support both fresh and established workspaces.
- Verify reopen/restart, ongoing collection and sealed evidence. Supporting code,
  a saved proposal, a successful socket connection or passing unit tests alone
  does not make the operator workflow complete.
- Where another party must authorize access, make that boundary actionable:
  show the public certificate/reference and required next step. Never bypass
  server ownership, permissions, signatures or separate approval requirements.
- Model and ontology are distinct, visible concepts. Preserve original evidence;
  semantic mappings are reviewed, versioned derivations. Custom fields and schema
  drift must be connection/resource scoped, not hardcoded around one CMMS.

## 4. Consistent TUI in every pass

- Apply a Material-inspired design adapted to terminals in every operator-facing
  change. UX is part of completion, not a separate cleanup milestone.
- Reuse layouts, spacing, typography emphasis, semantic colours, focus treatment,
  keyboard conventions and presentation components. Keep theme tokens, artwork,
  adapter declarations and tunable settings in their appropriate settings/assets.
- Always show loading/progress, empty, success, validation and failure states.
  Make the current step, primary action and safe way back obvious.
- Render structured data as labelled details, searchable tables, expandable
  trees, relationship views, timelines or before/after comparisons. No raw JSON
  or implementation code in normal operator flows. Explicit diagnostics/export
  may expose original evidence separately.
- Keep fingerprints, paths and important details fully accessible through
  wrapping/scrolling. Selection and bulk actions need clear scope and undo/clear
  behavior. Colour and Nerd Fonts must never be required to understand status.
- Verify the normal keyboard/controller path and representative terminal sizes.
  Report separately what render tests, real backend tests and manual terminal
  interaction actually establish.

## 5. Safety, evidence and security

- Preserve the sole WAL writer, seal-before-acknowledgement, hash integrity,
  source identities/revisions, exact submitted bytes and backward compatibility.
- Keep read-only Sources and sealed-data publication separate from audited
  commands. A write may enter through the TUI or MQTT, but must use the same
  application policy, approval, expiry, ownership and duplicate protections.
- Separate server acceptance from independently confirmed readback. Keep
  ambiguous outcomes visible, retain ownership and reconcile before retrying.
  Never change a requested value just to produce telemetry or silently extend
  an expired authorization. Deterministic/safety-critical control stays in the PLC.
- Treat schema mappings as data configuration, never as permission to mutate.
  Respect read-only fields, source workflow constraints and signature requirements.
- Never automatically trust a certificate, disable validation to pass a test,
  export a private key or silently replace existing identity/trust material.
  Bind reviews to exact settings/material and reject stale changes.
- Keep credentials and sensitive payloads out of logs, reports, debug output,
  examples and commits. Use protected storage and references. Handle partial
  local effects and failed receipts explicitly rather than claiming success.
- Bound memory, queues, concurrency, payloads, traversal, retries and timeouts.
  Keep deployment tuning in validated configuration, not scattered numeric
  literals. Name fixed protocol/format constants and preserve their meaning.
- Classify configuration before moving it: deployment budgets and operator
  settings use validated typed snapshots; wire/format constants remain owned
  by their protocol/domain. A configuration database stays behind a repository
  port, never global SQL lookups in core/UI/hot paths. Preserve the existing
  revision authority until an explicitly tested migration; no silent DB-to-file
  fallback. See docs/configuration-audit.md.
- Support Windows, macOS, Linux, Raspberry Pi, VMs and cloud deployments through
  portable boundaries. Storage selection, external disks, quotas and recovery
  must not assume a particular machine or fixed local path.
- Security, resource growth, concurrency and recovery are recurring review
  concerns. GMP/GAMP/CFR requirements need evidence and qualification; do not
  describe a feature or audit log as automatic regulatory compliance.

## 6. Diagnose and run a scoped gate

- Read the exact error, logs and affected path. Reproduce on native Windows when
  practical. State what could not be reproduced and what evidence supports a fix.
- Make the smallest complete change. Preserve existing callers, supported
  configurations and written data. Add a targeted regression test when existing
  tests would miss the issue. Use disposable fixtures for writes and failure tests.
- Use the pinned Rust toolchain in PowerShell. Reuse one Cargo target directory:
  CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2, KYUBI_SKIP_DOCKER_TESTS=1.
- For code changes, run cargo fmt --check, Clippy with -D warnings for affected
  crates, and focused tests. Run tests in the background with output to a log.
  Diagnose failures before claiming completion. Documentation-only changes need
  appropriate document/link/whitespace checks rather than unnecessary code gates.
- Do not run ignored tests or a full-workspace gate unless the user asks. An
  explicitly configured simulator rehearsal is distinct from enabling an ignored
  Docker suite; record its endpoint, trust setup and disposable-state boundary.
- Recheck the original workflow after the fix. Distinguish fixture verification
  from hardware, production, soak and platform qualification.

## 7. Ship and report honestly

- Keep one coherent fix per commit. Stage only its files and push only to the
  verified private Kyubi origin after its scoped checks pass. Tag meaningful
  milestones; never use a tag to imply unfinished capabilities are complete.
- Keep README, roadmap, relevant ADRs and operator instructions aligned with
  implemented behavior. Clearly separate shipped code, working end-to-end paths,
  planned work and unverified deployment claims.
- Continue authorized milestones in the agreed order without routine permission
  requests. Pause only for missing access, a required user decision, or a
  destructive action outside scope. Do not stop after every supporting component
  and present the larger operator task as finished.
- Never claim work continues in the background unless an actual tracked process
  is running. Do not promise automatic continuation across quota resets or app
  restarts without an available mechanism.
- Keep final reports short: root cause, actual behavior changed, verification,
  commit/tag and material unfinished or unverified work. Never say “complete”
  without naming the precise scope that passed its acceptance criteria.

## Current architecture correction

Common certificate orchestration now lives in kyubi-security, with distinct
OPC UA and HTTPS profiles and real secured-workflow tests. See
docs/shared-certificate-preparation.md for evidence and qualification limits.
Generic business connection setup, HTTPS setup UI and mTLS remain unfinished.
Do not repeat the same vendor-first implementation pattern.
