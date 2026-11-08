# Context as a Service — consolidated invention and delivery checklist

**Status:** Private working notes. Do not publish or commit to a public repository
before a filing decision. Patent candidates below are hypotheses, not findings of
novelty or legal advice. Counsel and a claim-specific prior-art search are required.

**Updated:** 2026-11-08

**Verified implementation baseline:** private `joe07leovin/Kyubi`, `main` at
`46c49dc`. This replaces the earlier `5c1e38e`/uncommitted-ingress snapshot.

This is the combined tracking view of the original capabilities, all 18 gap
items, seven milestones, seven patent candidates and verification corrections.
Original gap numbers are retained as T01–T18. Evidence and detailed acceptance
remain in the linked project documents; this checklist does not replace them.
Related execution plans: [integration](../integration-roadmap.md),
[delivery](../delivery-roadmap.md) and [verification](../verification-roadmap.md).

## How to track progress

- `[x]` means the stated, bounded deliverable has implementation evidence. It does
  not mean production qualification, patentability or the whole milestone is done.
- `[ ]` means unfinished, deferred, needs a decision, or needs verification; the
  label identifies which. Supporting code alone cannot close an operator workflow.
- Close development items only with a normal CLI/TUI workflow, relevant failure/
  restart checks, evidence, and a commit. Record platform/hardware limits.
- Keep suggestions, reviewed meaning, source observations and confirmed outcomes
  distinct. A hash proves integrity under its trust assumptions, not physical truth.
- This document records plans; it does not authorize new implementation or override
  [rules.md](../../rules.md), the approved roadmap, or the deferred ML decision.

## Product direction and boundaries

Kyubi is the collector and local execution runtime: adapters, local WAL and audited
command execution. Kokonoe publishes sealed data through MQTT JSON and Sparkplug B.
Nexo is the planned central hub for collectors, sites, users, configuration rollout
and command oversight; multi-source context building is a proposed extension.

**Context as a Service (CaaS)** is the proposed product framing: preserve source
observations, govern their meaning through reviewed versioned derivations, and
serve evidence-linked context with explicit uncertainty across systems. The target
loop is context → detected break → sealed prior state → reviewed ticket/action →
audited actuation → independent readback → governed enrichment → financial estimates.
This complete loop is not implemented today. Documents and home/IoT sources,
classifier, validation/fact ledger and financial estimation remain proposed work.
“Nothing hallucinates” and “any source/platform works today” are not supported claims.

## Implemented foundations — preserve and reuse

- [x] **C01 — WAL evidence:** hash-chained sealed records, sole-writer ownership,
  sync/durable-head mechanisms and recovery. Evidence: `crates/kyubi-wal`,
  [WAL design](../adr/0003-wal-storage-format.md); use the actual test records rather
  than assuming named chaos suites have recently run. Power-loss/soak and platform
  qualification must be reported separately.
- [x] **C02 — Stable source identity:** canonical `SourceChannel`, protocol codes
  and payload encodings. The current wire enums are closed; open extension is T01.
  Evidence: `crates/kyubi-core/src/channel.rs`.
- [x] **C03 — Reviewed mapping revisions:** human commissioning, retained bundles,
  audit history and rollback by a new activation. Evidence:
  [mapping lifecycle](../mapping-lifecycle.md), `mapping_*` and `mapping_review.rs`.
- [x] **C04 — File-selected ontology:** ONT-001 terms/schema can be loaded through
  `[edge] ontology`. This is not arbitrary ontology meta-schema support (T05).
- [x] **C05 — Rule-based assistance:** prefill, suggestion reasons/confidence,
  equipment grouping and review state machine; suggestions do not become approvals.
  Evidence: `mapping_prefill.rs`, `mapping_suggest.rs`, `mapping_confidence.rs`,
  `mapping_equipment.rs`, `mapping_review.rs`.
- [x] **C06 — Recovery/export foundations:** WAL-first delivery, business outbox
  mechanisms, gap/backfill recovery and Parquet projection exist. They do not prove
  a single fully migrated runtime for every adapter (T15).
- [x] **C07 — Egress ports and publishers:** core `Sink` and `WeftTransport` exist;
  MQTT JSON and Sparkplug publishers implement `Sink`. Evidence: `ports.rs`,
  `kyubi-mqtt/src/publisher.rs`, `kyubi-mqtt/src/sparkplug.rs`.
- [x] **C08 — Audited command machinery:** request/review/attempt/result records,
  policy/freshness checks, ownership and independent-readback confirmation exist.
  PLC execution remains a loopback simulator profile, not a production plant-write
  release. Evidence: [command gateway](../command-gateway.md), `command.rs`,
  `command_execution.rs`, `kyubi-command`.
- [x] **C09 — Business-action domain foundations:** vendor-neutral intent, review,
  execution and evidence types exist. Do not equate these with completed CMMS
  write-back/operator flows. Evidence: `business_action*.rs`,
  `business_execution.rs`, [CMMS roadmap](../cmms-roadmap.md).
- [x] **C10 — Read-only process exchange:** Rust supervises a bounded, versioned
  external-process business read contract. A Python fixture provides cross-language
  evidence; this is not installed-package PLC streaming or Java/C# qualification.
  Evidence: [plugin process contract](../plugin-process.md).
- [x] **C11 — Common operating-settings workflow:** MQTT, JSON ingress and native
  command-driver owners share file/F1 validation, review and revision actions.
  Collector restart, worker replacement and external-process restart are distinct.
  Evidence: [configuration audit](../configuration-audit.md), commit `46c49dc`.
- [x] **C12 — Reviewed gateway operating policy:** verified workspace capture,
  selected SDK/cleanup settings, policy digest/archive binding and separate gateway
  activation. Windows authenticated failure rehearsal and scoped Windows/Linux
  gates passed. No physical PLC write was performed in that rehearsal.
- [x] **C13 — Existing unavailable response:** native business ingress returns HTTP
  503 for `IngestError::Unavailable`. Broader overload/breaker work remains T14.

Raw evidence and semantics are deliberately separate: `RawReading` seals source
channel, payload, timing, quality and delivery metadata. It does not contain ontology
terms or mapping revision. Published `PayloadContext` carries mapping version/kind;
reviewed mappings and their audit evidence govern semantic attribution.

## Recent completed work — no need to repeat these passes

| Commit | Completed scope |
|---|---|
| `cfdc229` | Stream WAL startup verification; bound metadata allocations. |
| `3e0dcd4` | Declare publishing history-rebuild batches; preserve saved overrides. |
| `5c1e38e` | Apply captured input/index admission to business launch profiles. |
| `e337cf3` | JSON ingress limits through file/F1; honest activation boundaries. |
| `bb313aa` | Share native SDK policy between isolated read/write adapters. |
| `7b20573` | Bound gateway configuration input; redact parser excerpts. |
| `46c49dc` | Native command operating settings through reviewed workspace/file/F1; verified separate gateway consumption. |

Latest tag: `feature/native-command-settings-v1`. These commits do not establish
repository-wide configuration closure or complete plug-and-play hosting.

## Master development checklist — original 18 items

- [ ] **T01 — Open identity extension (design decision).** `Protocol` and
  `PayloadEncoding` are fixed enums today. Decide how independently installed
  implementations declare protocol/encoding identity. An append-only registry is
  a candidate design, not an established requirement or implemented feature.
  Preserve existing numeric codes, hashes and old WAL readers/data through an
  explicit versioned compatibility design. Proposed angle: extensible source identity.
- [ ] **T02 — Complete plug-and-play hosting (unfinished).** Versioned package
  identity/manifest, discovery/admission, declared settings/capabilities, common
  install/select/test/resource-selection/review/activate/reopen flow, lifecycle and
  streaming process contract, and bounded recovery/backpressure. Prove a replaceable
  second OPC UA implementation, a materially different protocol and an external
  process without shared host/TUI source edits. Static registration is supporting
  code only. Proposed angle: commissioned context without adapter lock-in.
- [x] **T03 — Generic egress port (corrected).** `Sink` already exists and is used
  by MQTT JSON/Sparkplug publishers. Remove the old claim that it must be invented.
  Additional destination adapters and installed-package egress stay open in T02/T04.
- [ ] **T04 — Outbound semantic translation (proposed).** Versioned destination
  schema, reviewed mappings and evidence-linked derivations for ONT-001/company
  models → proprietary platform JSON. Prove meaning and original evidence survive
  the boundary; bidirectional behavior needs separate evidence in each direction.
- [ ] **T05 — Importable standards/ontology shapes (unfinished).** Import company
  schemas/standard assets, version the meta-schema, identify standards from asset
  metadata, and decouple compiled ISA-5.1/ONT-001 assumptions. Preserve existing
  ontology files and reviewed mappings. Proposed angle: company-defined meaning.
- [ ] **T06 — Cross-ontology mappings (proposed).** Versioned company ontology ↔
  ONT-001 ↔ destination schema artifacts, suggestions and explicit human review;
  preserve units, relationships, provenance and uncertainty across translations.
- [ ] **T07 — Context classifier (deferred decision).** Select the ML approach only
  after the user's decision. Keep it behind the suggestion boundary; record model
  version, reason, confidence and evidence. Compare with rule-based prefill using
  agreed metrics. Proposals never self-activate, even if benchmarks improve.
- [ ] **T08 — Evidence-linked serving contract (proposed).** Every supported served
  assertion has evidence/derivation references or an explicit unverified/unknown
  status. Define freshness, conflicts, inference uncertainty and unsupported queries.
  Provenance alone does not guarantee factual correctness or prevent hallucination.
- [ ] **T09 — Fast/slow validation (designed, not built).** Bounded fast checks for
  quality, units, rate, range and spikes; explicit pending/provisional verdicts;
  asynchronous windowed checks referencing sealed WAL ranges. Goertzel, FFT/DFT,
  AR-pole/Laplace-domain and conservation methods are candidates requiring agreed
  applicability and validation. Respect the deferred model/analytics decision.
- [ ] **T10 — Network-assisted onboarding (proposed).** Bounded read-only LDS/mDNS/
  fingerprint probes, evidence-recorded findings, adapter proposals with confidence,
  human correction and wizard prefill. No automatic trust or activation.
- [ ] **T11 — Second-domain proof (unfinished).** Demonstrate another domain with
  its adapter, ontology and standard assets, such as home/IoT with an MQTT source.
  Show domain changes do not require shared core/TUI edits. Enum variants alone
  do not prove a working adapter or domain.
- [ ] **T12 — Nexo/context builder (planned).** Preserve the agreed registration,
  multi-site/user access, read-only visibility, rollout/command oversight and
  cloud/recovery architecture. Add multi-source fusion, relationships, document/
  manual ingestion and context queries as explicit later capabilities; reuse the
  existing mapping engines. Provider-neutral sync is not completed today.
- [ ] **T13 — Fact ledger (planned).** Governed consumption view linking source
  observations, verdicts, commissioned identities and derivation versions; retain
  audit references, access rules, freshness and explicit pending/conflict states.
- [ ] **T14 — Operational/configuration closure (partly implemented).** Continue the
  full [configuration acceptance inventory](../configuration-audit.md); do not
  restart completed scopes above. Remaining confirmed areas include command
  transport, gateway admission, other SDK/kernel defaults and Inspect/Python tuning.
  Assess breaker state, overload classification and bounds with evidence. HTTP 503
  already exists; 429/other signaling needs a deliberate policy, not a blanket fix.
  Review the header-limit declared maximum (`4294967295`), separately from its
  existing configurable default (`8192`). Do not misstate either as an allocation
  currently occurring. Retain installation/release and cybersecurity/recovery gates.
- [ ] **T15 — Native business runtime migration (unfinished).** Reuse native Rust
  transport/durability and supervised plugin boundaries; migrate the transitional
  Python runner's outbox/profiles/checkpoints with recovery compatibility. Do not
  remove old state or duplicate the host lifecycle. One durability mechanism per
  responsibility does not mean one shared WAL across independent collectors.
- [ ] **T16 — Break → audited ticket (proposed; CMMS flow still required).** Bind
  detection and sealed pre-failure WAL ranges to reviewed business-action intent,
  source-specific workflow/field constraints, execution and independent readback.
  General action types are not a completed operator workflow for openMAINT or any
  other CMMS/ERP/CRM. See [CMMS roadmap](../cmms-roadmap.md) and
  [business relationships/documents](../business-relationships-and-documents.md).
- [ ] **T17 — Outcome-driven enrichment (proposed).** Project command/ticket outcomes
  into known-issue relationships and ontology/context as versioned, reviewed
  derivations. Retain failed/uncertain outcomes; do not silently modify ontology.
- [ ] **T18 — Financial estimation (proposed).** Replayable cost, downtime and avoided
  loss estimates tied to sealed prior state, ticket and outcome evidence. Version
  assumptions/rates/models and report uncertainty separately from measured facts.

## Milestone checklist — dependency map, not a second task backlog

Retain the original seven milestone IDs. Detailed development/acceptance remains
in T01–T18 and existing project roadmaps. This ordering is a proposal, not permission
to resume deferred ML or skip configuration closure; record an agreed ordering change.

- [ ] **M1 — Adapter proof and operations:** T01/T02; T03 already exists; T14/T15
  alongside the agreed scope. Close only after the installed-package/operator proofs.
- [ ] **M2 — Company standards and ontology mapping:** T05/T06.
- [ ] **M3 — Classifier:** T07; **deferred pending the ML decision**. This is not an
  automatic prerequisite for unrelated approved platform work.
- [ ] **M4 — Validation and fact ledger:** T09/T13; keep model-dependent analytics
  conditional and do not describe the current design as a shipped workflow.
- [ ] **M5 — Human-commissioned discovery:** T10.
- [ ] **M6 — Central context and outbound translation:** T04/T08/T11/T12, following
  Nexo's agreed site/user/read-only/rollout/cloud milestones and actual deployment need.
- [ ] **M7 — Closed loop:** T16/T17/T18 plus independently confirmed commands/tickets.

## Patent-candidate checklist — not granted or verified claims

- [ ] **P1 — Evidence-preserving semantic attribution.** Candidate wording: seal source
  observations once, then govern meaning through separately reviewed versioned
  derivations retaining evidence references. Current evidence: C01–C03/C07.
  Do not claim ontology/mapping is embedded in each raw evidence hash at collection.
  Novel interaction and prior-art distinction remain unverified.
- [ ] **P2 — Human-commissioned derivations.** Mapping/settings review and activation
  evidence exists (C03/C05/C11/C12); ontology translations are proposed (T06).
  Specify which artifacts are immutable/audited and how machine proposals are
  prevented from self-activation; do not claim all artifact classes are implemented.
- [ ] **P3 — Grounded model proposals.** Model/evidence/version/confidence/reason into
  human commissioning. Rule-based assistance exists; ML behavior is deferred (T07).
- [ ] **P4 — Deferred evidence-linked verdicts.** Provisional fast checks followed by
  range-referenced windowed verdicts. Proposed, not implemented (T09/T13).
- [ ] **P5 — Commissioned discovery.** Sealed findings, adapter proposal and human
  correction as a derivation. Proposed (T10), not current package installation.
- [ ] **P6 — Governed operations loop.** Detection → evidenced ticket → approved
  actuation → independent confirmation → enrichment → estimates. Components exist,
  but the combined workflow is proposed and requires T16–T18 and qualification.
- [ ] **P7 — Traceable serving.** Evidence or explicit unverified status for supported
  assertions (T08/T13). Replace “hallucination-free” with a bounded, testable contract.

For every P-item, record the specific mechanism, what is implemented versus
proposed, dated evidence, closest prior art, material difference and supporting
measurements. A category name or a list of familiar components does not establish
novelty, non-obviousness or an inventive technical interaction.

## Verification corrections and filing checklist

- [x] **V01:** Baseline updated to `46c49dc`; obsolete “uncommitted ingress” section removed.
- [x] **V02:** Existing `Sink` and publishers recorded; old T03 gap corrected.
- [x] **V03:** Raw evidence hashing distinguished from governed semantic projection.
- [x] **V04:** All three committed settings owners and activation boundaries recorded.
- [x] **V05:** Existing 503 handling separated from remaining overload/breaker review.
- [x] **V06:** Absolute truth/hallucination claims replaced with traceability/uncertainty.
- [x] **V07:** Simulator/fixture evidence separated from production/hardware qualification.
- [x] **V08:** Classifier/analytics, full context loop and Nexo context extension marked planned/deferred.
- [x] **V09:** Unsupported “none of the competitors combines this” assertion removed.
- [ ] **V10 — Prior-art/competitor evidence:** research individual products, patents
  and publications relevant to each candidate, including UNS/ISA-95 contextualization,
  collectors, CMMS and industrial assistants. No uniqueness conclusion is established.
- [ ] **V11 — Counsel/filing:** obtain claim-specific novelty, inventive-step and
  disclosure review before a filing decision. This document is not that review.
- [ ] **V12 — Disclosure control:** review disclosure history, jurisdiction and filing
  strategy before any public presentation, demo detail, issue or repository release.
  Avoid publishing these notes or confidential implementation details prematurely.
- [ ] **V13 — Dated invention record:** keep authorship, Git history, ADRs, evidence
  and contribution records intact; establish an ongoing record rather than treating
  this checklist alone as proof of inventorship, priority or protection.

Reference guidance (not a prior-art search):
[USPTO non-obviousness](https://www.uspto.gov/web/offices/pac/mpep/s2141.html),
[EPO novelty/state of the art](https://www.epo.org/en/legal/guidelines-epc/2026/g_iv_1.html).

## This consolidation pass

- [x] Read repository rules and verify private origin/main/HEAD before editing.
- [x] Preserve all original 18 gap items and seven milestones/candidates with stable IDs.
- [x] Incorporate the verification findings without marking proposed work implemented.
- [x] Preserve unrelated local edits; no runtime/code/configuration changes in this pass.
- [x] Validate local links, all checklist IDs, completed commit references and whitespace.
  Runtime gates are not applicable: no runtime code, settings or behavior changed.
- Delivery is one documentation commit to the verified private origin; this is not
  a public disclosure or a development-milestone completion claim.
