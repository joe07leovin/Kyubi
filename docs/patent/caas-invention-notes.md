# Context as a Service — consolidated invention and delivery checklist

**Status:** Private working notes. Do not publish or commit to a public repository
before a filing decision. Patent candidates below are hypotheses, not findings of
novelty or legal advice. Counsel and a claim-specific prior-art search are required.

**Updated:** 2026-11-13 (new first section; the rest is the 2026-11-08 record)

**Verified implementation baseline:** private `joe07leovin/Kyubi`, `main` at
`46c49dc`. This replaces the earlier `5c1e38e`/uncommitted-ingress snapshot.

This is the combined tracking view of the original capabilities, all 18 gap
items, seven milestones, seven patent candidates and verification corrections.
Original gap numbers are retained as T01–T18. Evidence and detailed acceptance
remain in the linked project documents; this checklist does not replace them.
Related execution plans: integration (git aa90bf2),
delivery (git aa90bf2) and verification (git aa90bf2).

## 2026-11-13 update — read this section first

Everything below this section dates from 2026-11-08 and is kept as history. Since then the
product was rebuilt around installed packages and context as data, and the owner made the
decisions recorded here. Where the two disagree, this section and [WANT.md](../../WANT.md) win.
Baseline for this update: private `joe07leovin/Kyubi`, `main` at `4a92988`.

### The idea in one paragraph (not itself patentable)

**Kyubi turns archaic, siloed knowledge into reusable context** (the owner's statement of the
core, 2026-11-13). A plant's knowledge is old and scattered: in PLC programs and comments
written decades ago, HMI screens, alarm lists, spreadsheets, each vendor's own system, and the
heads of people close to retiring. Each silo is readable only by its own tool or its own
person, and none of it can be reused by another machine, another site or an AI. Kyubi reads it
where it lies (P13), has the people who know it confirm or correct it once with the reason
(P8), counts that as evidence (P9), and keeps the result in one signed form that every rule,
check, write, site and AI can reuse (P10-P12).

Other industrial data products move data first and add meaning afterwards, per plant, now with
AI help. Kyubi is context first: the meaning of a plant (what each signal is, what each kind of
machine has, why a limit is what it is) is captured once from where it already exists and from
the people who know it, kept as signed records with who, when and why, and everything else
(rules, checks, writes, AI) stands on it. An idea cannot be patented; the candidate methods
below are the specific technical ways it is done.

### What moved from "proposed" to "built" since 2026-11-08

- Every adapter, in and out, is an installed package behind one contract; the engine knows no
  protocol (old T01/T02/T03 are done in this form). Starter kit and version labels: task 018.
- Schema and naming are data packs with zero engine edits; a bench scores guesses right / wrong /
  unsure against answer keys that are independent of the packs (tasks 010-013).
- Outage logging by the host, the same for every source: one sealed gap per point with its
  cause, one "still down" record per interval, one "recovered" record (task 015).
- Still designed, not built: the signed definitions log and editions, evidence counts and
  weights, rules with rehearsal, doubtful readings, signing and roles, the AI gate, names read
  from project files. Counsel must be told which is which; a filing can cover designs.

### Candidate methods added or sharpened this week

Each is a hypothesis for counsel, not a finding of novelty.

- **P8 — Plant memory as a signed, superseding definitions log with mandatory reasons.** Names,
  dictionary sentences, limits and rules are records in an append-only signed log separate from
  the fact log; each change holds the previous hash, who, when and one plain sentence of why;
  nothing is deleted, only superseded; lookups come from a cache that is rebuilt from the log to
  identical answers. A site pins an edition (schema + naming + dictionary under one hash) and an
  unknown edition stops the site. Status: designed (WANT 2a3a4). Sharpens old P1/P2.
- **P9 — Evidence-weighted context without learned models.** Each dictionary sentence starts as
  a seed prior stated as counts; every confirm, correct and reject is counted per machine and
  per site on top; weights are recomputed from seeds plus the log, never stored as truth, with
  each site's influence capped; an opt-in export of words and counts only (never tags, values or
  site names) lets sites improve a shared edition; a new edition cannot be promoted if the
  bench score drops. Status: designed (WANT 2a3a4, 2a3a4b, 2a3a5); the bench exists. Replaces
  the ML framing of old P3.
- **P10 — Rehearsal as a signing precondition.** A rule, limit, write policy or AI agent cannot
  be signed until it has been replayed over a stated range of sealed history with outputs off;
  the replay result (how often it fired, what it would have written) is sealed beside the
  signature as evidence; rehearsal is repeated per site before that site's pin moves. The
  history replayed includes sealed outage records, so missing data is known, not smoothed.
  Status: designed (WANT 2b).
- **P11 — Doubtful readings from per-kind statements.** A dictionary states what cannot be true
  for a kind of machine; when a statement is violated the host seals a "doubtful" record beside
  the reading with the reason; the raw value is never changed; rules and destinations see the
  doubt. One statement applies to every machine of that kind at every site. Status: designed
  (WANT 2b2). Narrows old P4.
- **P12 — One gate for machine-originated writes.** A request from any outside AI agent takes
  the same path as a human one: a signed policy (role, point, range, rate) or two signers, an
  expiry the plant enforces, an independent readback, no automatic retry of an uncertain write,
  every step sealed; the agent's policy is signed only after its rehearsal (P10). Status: write
  gateway built against a simulator; policy, expiry and agent door designed (WANT 2c, 4).
  Sharpens old P6.
- **P13 — Names from where they already exist, as proposals with source trust.** Reader packages
  extract address, name, comment, unit and sort from PLC project, HMI and alarm files; each
  result is a proposal showing its source; disagreeing sources are shown side by side; each
  source earns its own trust from its confirm / correct counts; the file is kept as evidence by
  hash. Status: designed (WANT 2a3a3c).
- **The combination.** The strongest candidate may be the interaction: P8 holds the meaning, P9
  ranks it, P10 gates every change to it and every actor on it, P11 and P12 consume it, all over
  one sealed fact log that records its own gaps. Counsel should say whether to claim the
  combination, the parts, or both. Stated as a method: extracting meaning from heterogeneous
  legacy artefacts and from people, normalising it into one signed, superseding, evidence-
  weighted representation, and reusing that same representation across machines of a kind,
  across sites, and as the precondition for rules, checks, writes and AI agents.

### Prior-art scan, 2026-11-13 (a first pass by web search, not a patent search)

Six searches; patent claims were not read beyond the excerpts returned. This partly answers
V10 and does not close it.

| Candidate | Closest found | What it covers | Apparent difference (to verify) |
|---|---|---|---|
| P8, P13 | [US10528700B2](https://patents.google.com/patent/US10528700B2/en) industrial contextualization; [US20210096541](https://patents.justia.com/patent/20210096541) contextualization at device level | Tags mapped to an asset model on a gateway; smart tags carrying context metadata | No signed superseding log of meaning, no recorded reason, no edition pin that stops a site |
| P9 | [Cognite entity matching](https://docs.cognite.com/api-reference/concepts/20230101/entity-matching); [US20120284259A1](https://patents.google.com/patent/US20120284259A1/en) ontology generation with user confirmation | A trained matcher scored by confidence, refitted on confirmed matches; relationships shown to a user to confirm or reject | Learned model per tenant vs counted evidence on stated priors, recomputed from a log, capped per site, shared as words and counts only, gated by a score that may not drop |
| P10 | [US20140177821A1](https://patents.google.com/patent/US20140177821A1/en) testing and deploying rules (contact centre); rule preview / replay in security products ([Elastic](https://www.elastic.co/docs/solutions/security/detect-and-alert/validate-and-test-rules), [Panther](https://docs.panther.com/detections/testing/data-replay)) | Run a rule on past logs and compare with the expected result before deploying | Replay itself is known. Possibly new: replay result sealed as evidence and required for a cryptographic signature, over history that records its own gaps, applied to write policies and AI agents, repeated per site |
| P11 | [US7293400B2](https://patents.google.com/patent/US7293400B2/en) sensor validation and fusion (GE); [US10540225B2](https://patents.google.com/patent/US10540225B2/en) data validation; [DE102011084784A1](https://patents.google.com/patent/DE102011084784A1/en) plausibility between sensors | Rate and physical-limit gates per sensor, variance per sensor attribute, cross-check of two correlated sensors | Those are per sensor or per pair. Possibly new: statements per kind of machine from a layered dictionary, applied to every instance, result sealed beside an unaltered reading |
| P12 | Practitioner designs for agents proposing setpoints with operator approval ([example](https://www.omnimes.com/en/blog/mcp-has-reached-the-plc-how-to-connect-an-ai-agent-to-a-line-so-it-reads-data-and-a-human-approves-changes)); vendor MCP servers for reading | Agent queues a change, limits checked on the server, a human approves | Approval of agent proposals is known and this area is moving fast. Possibly new: signed policy with expiry enforced at the plant, readback, sealed chain, and rehearsal before the policy is signed |
| Sealed log | [US10805393](https://patents.google.com/patent/US10805393) audit data for industrial and IoT devices; [arXiv 2512.18560](https://arxiv.org/abs/2512.18560) signed readouts with hash chains tolerant of loss | Records chained by hash; verifiability that survives lost data | The chained log alone is known and should not be claimed alone. Relevant only as the base the other methods stand on |

Reading of the scan: no single source found combines these, and the owner's view that the
context-first combination is the distinctive part is consistent with what was found. That is
not evidence of novelty. Competitor products were checked only from their public announcements
([HighByte MCP server](https://www.automation.com/en-us/products/july-2025/highbyte-industrial-mcp-server-agentic-ai),
[HighByte agentic configuration](https://www.automation.com/article/highbyte-agentic-configuration-industrial-dataops),
[MaestroHub](https://www.siemens.com/en-us/products/maestrohub-foundation/)): they describe
AI-assisted modelling inside one installation and MCP access to it, not shared, counted,
signed context. Not yet searched: patents assigned to Cognite, Siemens, AVEVA, Honeywell,
Rockwell, Seeq, Sight Machine, Litmus and HighByte by name; alarm-management art (ISA-18.2
rationalisation tools); data reconciliation literature; IEC 62443 / functional-safety guidance
on machine-originated writes.

### Before anything is shown outside (V12, now urgent)

- Europe has no grace period: a disclosure before filing can end patentability there. The
  pilot with OT engineers, any demo, and any tutorial handed to an outside tool or person
  come after a filing, or under a signed confidentiality agreement.
- Ownership on paper: every contributor (the second team merging into the repository, the OT
  engineers whose corrections become packs) assigns their contribution to the company. The
  owner's own employment terms on side projects and employer-paid tools need checking.
- The repository stays private. Tutorials given to a third-party tool for cold testing contain
  only built programs and the tutorial text, never source or these notes.
- Trademark on the product names is separate, cheaper and quicker than a patent.
- Dated record (V13): WANT.md, CHANGELOG.md, tasks/ and Git history now carry the decisions
  with dates; keep them intact.

### For the first hour with a patent attorney

1. Which of P8-P13, or the combination, is worth a first filing, given the table above?
2. Is the "technical effect" needed in Europe clearest in P10 (integrity of changes to a
   control system), P11 (data integrity) or P12 (safe actuation)?
3. Does a first filing in Ireland or at the EPO, with the twelve-month priority period, fit the
   pilot dates, and what may be shown to pilot engineers under an agreement before it?
4. What must be on paper from contributors and from the owner's employer before filing?
5. What should stay a trade secret (the growing editions and their counts) and not be filed?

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

Framing from the 2026-11-08 architecture review: SaaS delivers software, PaaS
delivers platform; CaaS delivers governed meaning. The design principle is
“Legos everywhere”: a domain is an adapter pack plus an ontology plus standard
assets; a destination platform is an outbound translation adapter; the shared
core changes for neither. Pillar self-assessment from that review: source
neutrality designed but single-adapter proven (T01/T02/T11), offline-first
delivery built (C01/C06), egress ports exist with two publishers (C07),
ontology vocabulary swappable with the meta-shape fixed (C04/T05/T06),
classifier deferred pending the ML decision (T07).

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
- [x] **C07 — Egress ports and publishers:** core `Sink` and `KokonoeTransport` exist;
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
  `business_execution.rs`, CMMS roadmap (git aa90bf2).
- [x] **C10 — Read-only process exchange:** Rust supervises a bounded, versioned
  external-process business read contract. A Python fixture provides cross-language
  evidence; this is not installed-package PLC streaming or Java/C# qualification.
  Evidence: [plugin process contract](../plugin-process.md).
- [x] **C11 — Common operating-settings workflow:** MQTT, JSON ingress and native
  command-driver owners share file/F1 validation, review and revision actions.
  Collector restart, worker replacement and external-process restart are distinct.
  Evidence: configuration audit (git aa90bf2), commit `46c49dc`.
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
  full configuration acceptance inventory (git aa90bf2); do not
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
  other CMMS/ERP/CRM. See CMMS roadmap (git aa90bf2) and
  [business relationships/documents](../business-relationships-and-documents.md).
- [ ] **T17 — Outcome-driven enrichment (proposed).** Project command/ticket outcomes
  into known-issue relationships and ontology/context as versioned, reviewed
  derivations. Retain failed/uncertain outcomes; do not silently modify ontology.
- [ ] **T18 — Financial estimation (proposed).** Replayable cost, downtime and avoided
  loss estimates tied to sealed prior state, ticket and outcome evidence. Version
  assumptions/rates/models and report uncertainty separately from measured facts.

## Combined roadmap — execution order and task index

This combines T01–T18 and E01–E17 without dropping either layer. **D01–D07 are
execution stages from the accepted delivery order. M1–M7 are invention/vision
references, not delivery dates or prerequisites.** A shared M-number must not
postpone required local engineering until Nexo or the complete context loop.
Detailed T acceptance remains above; source engineering and qualification gates
remain authoritative in the linked roadmaps. Completed subscopes stay completed.

### Execution order

| Stage | Work and linked IDs | Exit evidence |
|---|---|---|
| D01 — current | Remaining configuration contract: E01, T14. | Remaining inventory classified/closed; file/F1 parity, captured non-default consumers, compatibility and failure evidence. Do not repeat the seven completed scopes listed above. |
| D02 | Installed-package adapter lifecycle and setup: T01/T02, E10; relevant E02 connection/security requirements. | Install/select/test/resources/review/activate/reopen/collect through the shared UI; independent same-protocol, different-protocol and external-process proofs; sealed evidence and bounded failure/recovery. |
| D03 | Native scheduled business connections: T15, E02/E03; relevant E05 schema discovery. | Generic JSON and vendor-plugin instances share the Rust host; credentials/trust, scheduling, durable delivery, profiles/outbox/checkpoint migration and runner switch work through normal setup. |
| D04 | Audited CMMS TUI write-back: E04, required operational part of T16; protected-field parts of E05. | Operator input → separate approval → guarded dispatch → audited result → independent readback, including openMAINT qualification, Reschedule semantics, duplicates and uncertain outcomes. This is required before the full M7 context loop. |
| D05 | Business relationships, company meaning, documents and indexing: E05/E06/E09; relevant T05/T06. | Connection-scoped schema/drift review, asset/event/ontology/manual evidence links and persistent queries work locally without requiring Nexo. Broader cross-ontology translation remains separately qualified. |
| D06 | Storage lifecycle and deployment/update/rollback: E08. | Installation/update/rollback, storage selection, retention, backup/restore and compression benchmarks preserve WAL/audit identity, pending delivery and user state. Local export improvements E07 can ship independently. |
| D07 | Nexo coordination and provider-neutral sync/recovery: foundation of T12. | Stable organisation/site/collector/asset IDs with optional location levels and separate assignments; site-scoped access/stale-edit protection/separate command approval; two collectors with separate WALs and outbound connections; TUI site selector showing freshness/revision/head/lag; audited rollout and locally rechecked commands/readback; reconnect, catch-up, backup and residency evidence. |

- [ ] **D01:** close the remaining configuration contract.
- [ ] **D02:** close the installed-adapter/setup workflow.
- [ ] **D03:** close native scheduled business setup and migration.
- [ ] **D04:** close usable audited CMMS write-back.
- [ ] **D05:** close local business context/schema/index workflows.
- [ ] **D06:** close storage lifecycle and deployment/update/rollback.
- [ ] **D07:** close the phased Nexo/cloud coordination workflow.

**Parallel gates:** installation/release preparation, cybersecurity review and
applicable scoped checks accompany every stage. E12–E16 are separate qualification
tracks; they do not block unrelated authorized local development. D06's broader
lifecycle milestone is not permission to postpone DevOps/release readiness until
then. E17's Git delivery outage is resolved for current pushes; CI/Releases access
is a separate question. ML/classifier/analytics and REPL remain deferred.

### Combined task table

“Future” means not assigned an implementation slot by the accepted execution
order. It is neither completed nor permission to start it. M references retain the
original vision map: M1 adapters/operations; M2 ontology; M3 classifier; M4
validation/ledger; M5 commissioned discovery; M6 central context/translation;
M7 the complete detection→ticket→actuation→enrichment→estimation loop.

| ID | Item | Layer | Current status | Execution stage / dependency | Vision reference |
|---|---|---|---|---|---|
| T01 | Protocol/encoding identity extension | Architecture | Design decision; closed wire enums today, existing codes/hashes must survive | D02 | M1 |
| T02 | Installed-package plug-and-play hosting | Architecture | Incomplete; native and bounded business-process foundations exist, full package/streaming workflow missing | D02 | M1 |
| T03 | Generic egress port | Foundation | Done for the stated port: Sink with MQTT JSON/Sparkplug consumers | Reuse; no rebuild | M1 |
| T04 | Outbound semantic translation | Product extension | Proposed; versioned destination schema/mapping and evidence needed | Future; use existing egress ports | M6 |
| T05 | Company standards and ontology meta-shapes | Architecture | Partly supported vocabulary; arbitrary meta-shapes/compiled assumptions unfinished | D05; required connection/schema pieces may precede it | M2 |
| T06 | Cross-ontology mappings | Product extension | Proposed; human-reviewed versioned artifact missing | D05 foundation; broader translation future | M2 |
| T07 | Context classifier | ML | Deferred; model size/location/approach undecided | Deferred user decision | M3 |
| T08 | Evidence-linked serving contract | Product extension | Proposed; provenance is not a truth guarantee | Future; T13/context serving | M6 |
| T09 | Fast/slow validation | Analytics | Designed, not built; model-dependent analytics deferred | Deferred decision; no implicit restart | M4 |
| T10 | Network-assisted commissioned onboarding | Product extension | Proposed; bounded findings/proposals and explicit trust/review required | Future after adapter foundation; not required for manual setup | M5 |
| T11 | Second-domain proof | Qualification/extension | Unfinished; an enum entry is not a working domain | After adapter foundation; no Nexo dependency | M6 |
| T12 | Nexo coordination plus later context builder | Platform/extension | Planned; fleet/site/user/rollout/cloud foundation precedes fusion, graph and documents | D07 foundation; context builder future | M6 |
| T13 | Fact ledger | Product extension | Planned; observations/verdicts/identities with evidence and uncertainty | Future; related local context foundations | M4 |
| T14 | Operations/configuration hardening | Engineering | Partly complete; 503 exists; exact remaining inventory/breaker/overload/header-range review open | D01 plus recurring cross-stage gates | M1 |
| T15 | Native business runtime migration | Engineering | Foundations exist; scheduled instance composition/migration/runner switch unfinished | D03 | M1 |
| T16 | Break → evidenced ticket | Engineering/extension | CMMS write-back required; automated detection-linked loop proposed | D04 CMMS; full loop future | M7 |
| T17 | Outcome-driven ontology/context enrichment | Product extension | Proposed; reviewed derivations, including failures/uncertainty | Future after audited action foundations | M7 |
| T18 | Grounded financial estimates | Product extension | Proposed; replayable versioned assumptions and uncertainty needed | Future after evidence/outcome foundations | M7 |
| E01 | Remaining configuration contract | Engineering | Current, partly complete; do not reopen completed planner/dedupe/channel/SDK/MQTT scopes wholesale | D01; exact remainder in configuration audit | M1 / T14 |
| E02 | Generic business connection setup, HTTPS UI and mTLS | Engineering | Open; shared certificate primitives do not close setup or mTLS | D02/D03 | M1 / T02/T15 |
| E03 | Scheduled native business instances and runner switch | Engineering | Open; active compatibility runner not yet migrated | D03 | M1 / T15 |
| E04 | CMMS intake/admission/guards, Business-tab input, openMAINT and Reschedule qualification | Engineering | Open; approval/readback/duplicate/uncertainty acceptance required | D04, not postponed to M7 | T16; contributes to M7 |
| E05 | Custom business fields, schema drift and protected actions | Engineering | Open; connection/resource scoped, vendor-neutral shared mechanisms | D03–D05 as required by each flow | T05/T06/T12/T16 |
| E06 | Asset/event/ontology/manual/document relationships | Engineering | Open; local evidence workflow | D05; no Nexo dependency | T12; contributes to M6 |
| E07 | Parquet mapping enrichment and auto-partitioning | Engineering | Open extensions; sealed export already exists | Independent local export track | T04/T13; related M6 |
| E08 | Storage retention, backup/recovery, compression, packaging/update/rollback | Engineering | Open, phased; release preparation starts alongside earlier work | D06 plus early delivery gates | Cross-cutting operations |
| E09 | Persistent business query indexing | Engineering | Open persistent-query work; avoid rescanning WAL as the routine query path | D05; no Nexo dependency | T12/T13; related M6 |
| E10 | Established-workspace profile editing and native-terminal/live-handover qualification | Engineering/qualification | Open; existing secured OPC UA setup is not absent | D02/D03; qualify corresponding flows | T02 / M1 |
| E11 | REPL | Product extension | Deferred | Deferred; outside current execution | No assigned M |
| E12 | v0.1.0-rc.2 Actions/Releases and downloaded-artifact upgrade rehearsal | Qualification | Pending authenticated CI/Releases verification; Git push success is not CI evidence | Parallel release gate | Cross-cutting |
| E13 | Raspberry Pi qualification | Qualification | Device exists; hands-on access/platform/storage qualification pending | Parallel device gate when available | Cross-cutting |
| E14 | Cross-platform memory/WAL/lag/catch-up soak | Qualification | Pending; scoped functional tests are not soak | Parallel sustained-run gate | Cross-cutting |
| E15 | Regulated WAL export/restore, access/signature/encryption qualification | Qualification | Pending target-environment evidence; no automatic compliance claim | Parallel release/regulated gate | Cross-cutting |
| E16 | macOS/ARM, power-loss and production history-server qualification | Qualification | Unverified for the stated deployment claims | Parallel platform/hardware gates | Cross-cutting |
| E17 | GitHub delivery and outage fallback | Operations | Current delivery restored: implementation/tag and documentation pushes succeeded; local-commit fallback remains authorized | Resolved current outage; monitor per delivery | Cross-cutting |

### Source and closure rules

- E01/T14: configuration audit (git aa90bf2), including the complete
  carried-forward acceptance contract. A completed supporting commit does not
  close the whole configuration milestone.
- D01–D07/E02–E11: accepted delivery order (git aa90bf2),
  integration roadmap (git aa90bf2), CMMS roadmap (git aa90bf2),
  [business schema](../business-schema-workflow.md),
  [relationships/documents](../business-relationships-and-documents.md), and
  [Parquet design](../adr/0010-parquet-export.md).
- E12–E16: verification roadmap (git aa90bf2),
  [regulated WAL](../regulated-wal.md), and the corresponding platform/audit evidence.
  “Pending access” must not be copied forward as “blocked” without current evidence.
- E17: successful private pushes of `46c49dc` and `5f8d9ed` resolve the prior Git
  outage for this snapshot. Actions/Releases and real-device access remain separate.
- Keep T/M/P IDs stable for historical references. D-stage mapping organizes current
  delivery; it does not declare all linked invention items prerequisites or shipped.
- Each closure records its exact operator outcome, evidence, commit and remaining
  qualification. Preserve original WAL/data, shared ports, file/TUI parity, stale
  edit/approval protections and the existing rules in every implementation pass.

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

## 2026-11-08 amendment

- [x] Add the SaaS/PaaS/CaaS framing, "Legos everywhere" principle and pillar
  self-assessment to the product-direction section; no claims strengthened.
- [x] Add E01–E17 standing engineering obligations mapped to T-items, sourced
  from the delivery/verification roadmaps and configuration audit; the source
  checklists remain authoritative and unchanged.
- Documentation-only change: no runtime code, settings or behavior modified;
  local links rechecked against existing files.

## Combined table/roadmap amendment (2026-11-08)

- [x] Preserve all T01–T18 and E01–E17 rows, completed foundations and patent candidates.
- [x] Combine status, execution-stage and vision references without making M6/M7
  a dependency for local indexing, storage or required CMMS write-back.
- [x] Correct stale Git/access/device statuses and preserve deferred ML/REPL decisions.
- [x] Retain the staged product-framing/engineering additions that preceded this edit.
- [x] Validate all 35 combined task rows, seven execution stages, retained M/P
  references, local links and whitespace. Delivery is one private documentation
  commit; no runtime code, settings or behavior changed.

## Inventor's notes, 2026-11-22 (owner and reviewer; design as built or approved)

Not legal advice; for the patent attorney. Keep confidential until filed.

1. **Context from behaviour and documents, fused as evidence with approval.** Per-tag constant-memory
   maths (range, steps, rate, jitter, CUSUM onsets, single-frequency DFT, FFT sweeps, response/AR
   poles, conservation balances) and document readers (DEXPI, P&ID OCR and symbols, manuals, notes)
   all emit evidence with its source (tag window or document page) to ONE context engine, which
   proposes ontology changes (machine, measure, relation); a person confirms, by group or pattern;
   every confirmation is sealed with the evidence it covered; drift against the stored fingerprint
   returns a name to "re-confirm"; corrections propagate to outputs from a stated time.
2. **One model, many schemas from a sealed log.** Each schema is data (levels bound to ontology
   types, naming rules, filters); its names are a read side kept current from the log (only what
   changes), with a reverse table from any schema's name back to the one signal; history follows a
   rename because read sides key on raw identity and resolve names at read time.
3. **CLR plus engine bus.** Every wire language is a two-way profile onto one typed model; only the
   CLR converts. Every engine (rules, maths, naming, context, learning, document, generator) plugs
   into one contract: subscribe to changes, own state with checkpoint, seal results through its own
   record kinds, answer through a read side, declare pools and budgets; engines never call each
   other; the bus owns shutdown order.
4. **Plant-specific learned models with sealed provenance.** Normal range per operating state,
   relation curves (e.g. pump current vs drive frequency), small weight-and-bias models; each a
   sealed version with its data window, settings and scores; approved before any rule uses it;
   offered across sites only by consent.
5. **Guarded writes measured against the process.** Limits as data, second-person approval with
   expiry, exactly-once by sealed command id, read-back "written" and process-value "reached"
   within a tolerance and settle time taken from the learned response model.
6. **Documents filed into the ontology.** Uploads are stored once by content, filed to model views,
   attached to machines and relations as evidence, searchable by a local vector index, and every
   answer quotes its source page.

## Inventor's notes, 2026-11-24 (confidential)

7. **Self-describing Modbus by identity, behaviour and physics.** For a register-only protocol
   with no names, the system (a) asks the device who it is (Modbus Read Device Identification,
   serial/model registers) and selects a known map; (b) fingerprints its register shape (present,
   changing, constant, monotonic counters, small-integer state sets); (c) decodes types and word
   order by plausibility and smoothness; (d) **verifies the proposed map with physical laws across
   registers** (e.g. V x I x PF ~= active power; energy = integral of power; frequency near the
   grid nominal; phase symmetry; pump current rising with its run state), so the device proves
   its own map without a document; (e) a person confirms with the evidence shown; (f) confirmed
   maps become shareable packs (opt-in, maps only, never data), so one site's confirmation makes
   every site recognise that device: a network effect of plant knowledge.
8. **Meaning from control programs and HMI projects.** Tag names, comments, value meanings
   (CASE/enumeration tables), machine kinds (function-block instances), relationships (outputs,
   interlocks) and limits are extracted from PLC program exports and SCADA/HMI projects through
   one generic IEC 61131-3 reader with vendor formats as data, each finding cited to file and
   line, cross-checked against live behaviour, confirmed by a person and reused across sites.
