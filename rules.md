# Kyubi engineering rules

These are the standing rules for work in this repository. Read them before
planning, editing, reviewing or claiming completion. Follow the user's current
scope and explicit decisions; do not silently weaken these rules or treat a
roadmap as permission for unrelated changes.

For tool-neutral onboarding, navigation and contributor/agent handoffs, follow
[AI_PLAYBOOK.md](AI_PLAYBOOK.md). This file remains engineering-policy authority;
the playbook and thin tool entry points do not replace its complete contracts.

## Current interface decision — 2026-11-09 (supersedes web-primary direction)

The user explicitly requested web deletion and approved design 014 r2 removal:
“go ahead and implelemnt delete the web”. Remove web presentation/transport and
launchers; preserve shared application services, existing non-web callers and
saved data. Do not build a replacement UI; the user will provide its UX.
PLC4X drivers are the primary driver integration; Kyubi-owned adapters coexist
through the same host contract. No new OPC UA implementation is prerequisite
for this pass. See ADR 0038 and story/design 014.

Older web-specific obligations below describe the withdrawn presentation
contract. For this removal and adapter repair, file/CLI workflows use the same
validated application actions; do not claim missing flows complete or recreate
the web to satisfy obsolete wording. Safety, configuration authority, approval,
agnostic boundaries and real runtime verification requirements remain mandatory.
The second-OPC-UA proof is replaced for this pass by real PLC4X integration plus
an independent Kyubi-owned adapter, following the user's explicit correction.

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
- Read [the per-pass checklist](docs/development-checklist.md) and create or
  resume a story in [docs/stories](docs/stories/README.md) from its template
  before implementation edits. This applies to every pass, including small fixes,
  tooling and documentation. Record observable numbered acceptance criteria,
  scope/non-goals, ownership/reuse/variation, risks and the smallest sufficient
  verification gate; set Ready for discussion. Present the design and obtain
  explicit approval under the design discussion gate before implementation.
- Create a separate story-linked technical design in
  [docs/designs](docs/designs/README.md) before implementation, including fixes,
  tooling and documentation. Use the template and mutual story/design links.
  Map specific applicable ADR decisions/amendments to the proposed ownership,
  contracts/flow, alternatives, configuration/safety/UX and AC verification.
  Read the actual ADRs: a filename list or a design document alone is not proof
  of conformance. The story is Ready only when its design is Ready.
- Record and resolve material ADR gaps/conflicts before dependent implementation;
  a new/materially changed architecture decision requires a linked ADR proposal
  with its amendment/supersession relationship. Routine conforming work records
  why no ADR change is needed. Do not silently rewrite accepted decisions or use
  an older ADR to waive current user requirements. Pause only for a genuinely
  required decision or the explicit design approval gate. Do not add repetitive
  approvals for routine steps within an already approved design.
- Keep design/ADR/AC mappings current before material implementation changes,
  and record final as-built conformance, deviations and evidence at closure.
  Designs explain the approach for new contributors; stories retain execution
  evidence. Neither replaces the full parent acceptance or creates another backlog.
- The story is the canonical execution/evidence record for that pass, linked to
  the existing task/roadmap's complete acceptance contract. It is not another
  milestone backlog or permission to narrow the user's outcome. Carry unfinished
  parent criteria across passes and identify the exact criteria satisfied here.
  A small story may be concise; a supporting commit cannot close a missing
  operator workflow. Follow the configuration/adapter contracts below.
- Record necessary scope/acceptance/gate changes and their evidence before
  dependent edits; do not silently weaken criteria. Unrelated findings stay in
  their existing backlog. Close the story only with criterion-level evidence,
  actual gate results and scoped delivery; name any delivery/qualification gaps.
  These Markdown instructions are review gates, not automated enforcement.

### During implementation: enforce boundaries and usability

- Implement common mechanisms in shared capabilities and protocol rules in
  adapters. Composition may register/wire concrete implementations; it must not
  become the home for reusable business logic or duplicate lifecycle engines.
- Reject new shared-layer protocol/vendor imports, identity-name checks,
  duplicated generic services, hardcoded endpoints/paths, platform assumptions
  and deployment-tuning literals. Use validated settings and injected ports.
- Check SOLID, cohesion, coupling and dependency direction in the actual diff.
  Calling a class generic or exposing a trait does not establish loose coupling.
- Include the shared web design, all relevant states, actionable errors and
  structured presentation in the same pass. Reuse the application action across
  interfaces; do not implement separate policy in a screen or transport handler.
- Preserve existing data/callers and safety guarantees. Exercise failure,
  cancellation, duplicate/stale/concurrent requests and recovery where affected.
- If evidence exposes a boundary mistake, correct it before making another copy.
  Do not defer architecture or usability debt merely to report a milestone done.

### Before committing: mandatory review gates

Review every item below against the final diff. Record PASS with concrete
evidence, NOT APPLICABLE with a reason, or BLOCKED with the remaining work in
the pass story's closure notes. Keep this proportionate and link existing logs
rather than copying them. No new reporting service is required.

| Gate | Required evidence |
|---|---|
| Scope and ownership | Correct private checkout; only this pass's files; existing edits preserved. |
| Agnosticism and coupling | Shared capability/adapter/composition boundaries identified; dependencies point inward; another adapter does not require shared UI/domain/runtime edits. |
| Configuration | Every affected tunable has a declared setting, unit, validation, authority, file/web access and activation behavior; remaining literals are classified under the contract below. |
| Adapter extensibility | For adapter-host/setup changes, installed-package discovery, shared wizard and lifecycle evidence meet the plug-and-play contract below; a trait alone is insufficient. |
| Reuse | Existing mechanisms reused; no parallel implementation of durability, certificates, retries, policy or lifecycle. Claimed shared features work with two materially different consumers. |
| Operator outcome and web | Acceptance path works through its normal entry point; consistent design/states; no raw JSON in ordinary flows; reopen/activation/collection evidence where relevant. |
| Safety and compatibility | Existing formats/data/callers preserved; WAL, approvals, independent readback, ownership and ambiguous outcomes protected where affected. |
| Security and resource bounds | Secret handling, trust/encryption, memory/queue/disk growth, timeouts, concurrency and cancellation reviewed where affected. |
| Verification | Required scoped gates passed; regression and original-workflow evidence recorded; failures diagnosed and qualification gaps named. |
| Documentation and delivery | Explicit design approval and approved revision/scope recorded; documentation and required explanatory diagrams match behavior; diagram checks/coverage limits recorded; precise completion scope; one coherent commit, verified private push, meaningful tag if warranted. |

A failed or blocked required gate prevents calling the pass complete. Do not
mark agnosticism NOT APPLICABLE merely because only one adapter is currently
installed. A narrow adapter-only fix need not invent a second protocol, but
must not introduce shared coupling; a shared-capability claim needs the second
consumer proof. Documentation-only work still checks scope, architectural
accuracy and delivery, with code/UI/runtime gates explicitly inapplicable.

After a verified pass, prepare the next authorized roadmap design and present it
for discussion. Implement only after its explicit approval; continue routine steps
within an already approved design without repeated approval. Never substitute completion of a supporting pass for completion
of the requested operator workflow.

## Technical design discussion and approval gate

After preparing the story-linked technical design, present it to the user/design
owner for discussion before development. Include the design path and revision,
explanatory diagram, outcome/scope, ADR conformance, alternatives/trade-offs,
configuration/safety/UX implications, strict acceptance and scoped verification.
Read-only investigation and story/design preparation are allowed before approval;
implementation edits and implementation-driven runtime changes are not.

Mark the design and story **Awaiting approval** after presentation. Development
starts only after explicit approval of the presented design/revision/scope. Record
the approver, date, exact approval message/reference, approved revision and scope in
both linked records. Ready means prepared for discussion, not permission to develop.
Silence, elapsed time, prior blanket access, roadmap authorization or a generic
continue instruction must not be inferred as approval of a newly prepared design.
Never invent or retroactively backdate approval.

Material changes to approved scope, design, ADR decisions, safety or acceptance
return to discussion and require renewed approval before dependent implementation.
Within the approved design, proceed through implementation, checks and authorized
private delivery without asking after every routine step. A different unapproved
design needs its own approval. Approval never waives safety, access or test gates.
These are mandatory contributor review requirements, not automated enforcement.

```mermaid
flowchart LR
    DESIGN["Story-linked design and explanatory diagram"] --> PRESENT["Present revision for discussion"]
    PRESENT --> WAIT["Awaiting explicit user approval"]
    WAIT --> APPROVED["Record revision-bound approval"]
    APPROVED --> DEVELOP["Development and scoped verification"]
    DEVELOP -->|"material change"| PRESENT
    DEVELOP -->|"within approved scope; gates pass"| DELIVER["Authorized commit / private push"]
```

## Technical documentation diagram contract

Every technical document must contain a diagram explaining what its components,
concepts or steps are and how they relate. This includes ADRs, technical designs,
architecture, interface/protocol, configuration, security, deployment/recovery and
technical operator/developer guides. A link to another document, a table, a generic
placeholder or prose alone does not satisfy this requirement. Concise designs,
including documentation-only designs, cannot waive their diagram as N/A.

- Prefer repository-native Mermaid; use component/relationship, sequence, state,
  data-flow or a clear labelled text diagram suited to the subject. No external
  rendering service, new dependency or particular editor is required.
- Label nodes, arrow meanings, ownership and relevant system/trust/storage
  boundaries. Separate implemented, proposed and unverified behavior explicitly.
  Explain the diagram in nearby prose and link actual source/ADRs where applicable.
- Keep diagrams consistent with contracts, code and as-built decisions in the same
  pass. Check syntax/structure, readability and links; record whether actual
  rendering was verified. Do not claim a rendered preview from structure checks.
- Review this before marking a technical design Ready and before closing a pass.
  New or edited technical documents must comply. Existing missing diagrams remain
  unfinished documentation under this same requirement, not exempt or retroactively
  compliant; preserve historical decisions and record outstanding coverage honestly.
- These are mandatory contributor review gates, not an assertion that a CI hook,
  model or editor automatically enforces diagram presence or correctness.

```mermaid
flowchart LR
    DOC["Technical document and its subject"] --> DIAGRAM["Labelled components / relationships / flow"]
    DIAGRAM --> CHECK["Source and contract consistency; structure / render evidence"]
    CHECK --> READY["Design Ready / pass documentation gate"]
    CHANGE["Behavior or design changes"] --> DOC
```

## Non-negotiable configuration acceptance contract

- Operator-adjustable behavior belongs in documented settings, including adapter
  settings, limits, capacities, retries, timeouts, refresh/poll intervals, paths,
  endpoints and tunable presentation. This applies to every affected language,
  adapter and platform, not just the Rust host or currently used demo.
- Provide a settings-file interface and the common web interface over the same
  validated schema and update action. Declare the single revision authority for
  each setting and its precedence explicitly. A database or a bootstrap-only
  asset is not a substitute for the requested operator settings-file workflow.
  No competing live values, silent fallback or undocumented overrides.
- Reuse existing validation, revisions and audit infrastructure. Do not add a
  store, configuration framework or service merely to relocate literals. Changes
  to existing authority require a tested migration preserving saved values,
  provenance, secrets/references, stale-edit protection and recovery. Historical
  ADRs describe shipped behavior; they do not waive newer acceptance requirements.
- Declare name, meaning, unit, default source, allowed range, owning component,
  secret treatment and activation/restart behavior for each setting. Load and
  validate a snapshot at the appropriate boundary; inject it into consumers.
  No SQL/file reads per observation or render, and no duplicated UI/CLI policy.
- Reject deployment-tuning literals in production paths. Renaming a tunable to
  a const, hiding it in Default/fallback code, or copying it into another adapter
  does not satisfy this rule. Defaults belong in the owned settings asset/schema.
- Classify remaining numeric/string literals in the affected paths: configurable
  policy; immutable protocol/format/mathematical definition; structural arithmetic;
  test fixture; or unresolved. Fixed definitions must be named/owned where that
  clarifies their meaning. A safety ceiling must have a documented invariant;
  do not relabel an arbitrary operating default as a ceiling to avoid configuring it.
- Acceptance includes a non-default value through file and web, shared validation
  and stale-edit rejection, reopen/restart, actual consumer behavior and visible
  invalid/missing/corrupt-store handling on disposable state. Merely storing a
  value does not prove its consumer uses it. Test precedence and migration when
  authority changes; preserve the previous active snapshot after failed activation.
- Do not claim "fully configurable", "all numbers moved" or "no magic numbers"
  from a partial search/migration. Such a claim requires a repository-wide inventory
  with every relevant match classified and unresolved tunables closed. For a scoped
  fix, name the exact covered paths and retain outstanding work in the checklist.

## Non-negotiable plug-and-play acceptance contract

- An adapter is an independently identified implementation, not a protocol name
  or a configured endpoint. Multiple implementations of the same protocol,
  including a second OPC UA adapter, must coexist without identity collisions.
- An installed adapter package declares its versioned identity, configuration
  schema, capabilities, resource kinds and supported operations. The shared host
  discovers/registers it and the same wizard renders its declared requirements.
  Package installation/registration is allowed; editing shared host/domain/TUI
  source or adding a vendor switch is not the plug-and-play installation workflow.
- Cover the actual operator path: install/register, discover/select adapter,
  enter settings and credential/trust references, test, discover or declare
  resources according to capability, select data, review/activate, collect and
  inspect sealed WAL evidence. Reopen and continue collection. Unsupported
  capabilities must be explicit, with an actionable supported path where possible.
- Support native and external-process boundaries without making an in-process
  Rust trait the only extension point. Language-neutral contracts must include
  the lifecycle/data operations needed by the claimed adapter class. A business
  page-decoding contract is not proof of a live PLC streaming-adapter contract.
- Rust owns shared admission/budgets, supervision, cancellation, restart/reconnect
  coordination, credentials, durable delivery/acknowledgement and audit. Adapters
  own protocol/session/driver rules behind those ports. Do not duplicate the host
  lifecycle or grant device writes through a read-only ingress capability.
- Prove host extensibility with two independent adapter implementations, including
  a replaceable second OPC UA implementation for the same-protocol requirement,
  plus a materially different consumer for claims of protocol independence.
  Exercise an external-process consumer for language-neutral hosting claims.
  Label fixtures and unqualified languages/platforms honestly; these proofs are
  required for the corresponding host milestone, not for unrelated narrow fixes.
- Acceptance must also cover invalid manifests/settings, duplicate identities,
  unsupported versions/capabilities, disconnect, cancellation, failed activation,
  bounded backpressure and restart/recovery. Check that adding the second package
  needs no shared source edits and preserves source identity, WAL and receipts.
- Do not call a trait, static factory, hardcoded registration, saved proposal,
  isolated decoder test or one successful connection "plug-and-play complete".
  They are supporting code until the installed-package workflow passes.

## No bypass or completion by relabelling

Budget, convenience, the first installed adapter and passing unit tests are not
exceptions to these contracts. Do not silently weaken them, mark required missing
work NOT APPLICABLE, defer it under a new milestone, or edit the guidelines to
legitimise the current implementation. Only an explicit user scope/requirement
change can change acceptance; record it without rewriting historical evidence.

Before delivery, report each acceptance item as VERIFIED with concrete evidence,
UNFINISHED with the remaining work, or BLOCKED with the actual dependency. A
smaller supporting change may be committed honestly, but the requested workflow
remains unfinished and authorized work continues. Completion requires the normal
CLI/TUI path against the real backend/event loop, not only separate controller
and backend tests. Guidelines/checklists alone do not constitute executable
enforcement or prove the implementation now complies.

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

## 4. Consistent operator UX in every pass

### Current web direction and shared presentation requirements (2026-11-09)

The user selected React/TypeScript web as the primary-interface direction.
Read the [web parent and child contracts](docs/stories/2026-11-09-002-web-operator-workspace.md)
and [architecture r1](docs/designs/2026-11-09-002-web-operator-workspace.md).
Production migration remains subject to explicit approval of that design and
[ADR 0036 proposal](docs/adr/0036-web-primary-operator-interface.md). Preparing
documents is not permission to implement. Preserve current CLI/TUI and data;
do not use the legacy terminal guidance below to justify another broad visual pass.

- Combine Bauhaus functional order/type hierarchy with Material interaction and
  accessibility. Keep all six named workspaces; setup is inside Configure.
- Minimal means useful content and explicit actions, not missing labels or hidden
  risk. No marketing hero, ornamental metric-card wall, decorative gradients,
  AI badges or pipeline canvas. Apply UX laws through actual operator acceptance.
- Central versioned theme owns concrete styling defaults, including typography
  family, size, weight, line height and letter spacing; colours, spacing, geometry,
  density, motion and breakpoints. Component SCSS references semantic tokens only.
- No inline style attributes, React style props, JavaScript style mutations or
  runtime CSS-in-JS injection. Libraries must comply too; reject incompatible
  virtualizers/positioning rather than silently exempt them. Static compiled
  theme stylesheets/classes are allowed. Automated enforcement must be implemented
  and evidenced before claiming it exists.
- Reuse Rust application validation/queries/authority across transports. UI is not
  another policy, credential, command or WAL engine. Runtime settings keep their
  appropriate declared owners; theme tokens do not replace operational policy.
- Eliminate unnecessary async waterfalls; parallelize only independent bounded
  reads, split workspace bundles, deduplicate/cancel reads and render bounded tag
  windows. Memoization needs measured benefit. Never parallelize required command
  ordering or automatically retry ambiguous writes. Next.js-specific advice does
  not mandate a Node service. Apply focused verification, not full suites by default.
- Do not turn an observed tag count into a fixed product limit or performance
  claim. Vary catalogue cardinality, sources, event/poll rates and payload sizes;
  bound pages, subscriptions, queues and rendering independently. Coalescing UI
  paints must not discard durable observations/audit. Declare configured and tested
  capacities and show overload/catch-up honestly.

### Existing terminal behaviour to preserve

The following describes retained terminal behavior only. It does not require
terminal changes in web passes or authorize new TUI feature development.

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
- For code changes, run cargo fmt --check, affected all-target Clippy with
  -D warnings, and the story's focused regression/workflow tests. Widen crate,
  consumer or platform scope only for a recorded interaction, failure or coverage
  reason. A scoped Linux suite is not a full-workspace gate; a milestone does not
  itself authorize full-workspace/ignored tests. Do not repeat passed checks
  without a new change or unresolved concern. Run tests in the background with output to a log.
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
- Continue authorized milestones in the agreed order, presenting each technical
  design for discussion and obtaining explicit approval before development.
  Within an approved design, avoid routine permission requests. Pause for its
  approval, missing access, a required decision or destructive work outside scope. Do not stop after every supporting component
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
