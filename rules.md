# Kyubi engineering rules

These are the standing rules for work in this repository. Read them before
planning, editing, reviewing or claiming completion. Follow the user's current
scope and explicit decisions; do not silently weaken these rules or treat a
roadmap as permission for unrelated changes.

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

The OPC UA setup flow works against a simulator, but common certificate
orchestration still needs extraction from its OPC UA implementation. The next
shared-security milestone must preserve that flow and demonstrate reuse with
HTTPS before it is called protocol-agnostic. Generic business connection setup
remains unfinished. Do not repeat the same vendor-first implementation pattern.
