Owner's design rev 2, 2026-11-30, parked, under review

Kyubi Target Architecture: PLC Code-Generation Pack (Parked)
Kyubi separates plant observation from plant actuation across two coupled paths. The telemetry path ingests field state into the sealed log for rules, history, and delivery. The control path moves from offline engineering specification to verified program generation, commissioning checkout, and gated live writes.
Three records govern the boundary between design and live execution: a new Signed Engineering Release (Record A) paired with Kyubi's existing Signed Approval Policy (Record B) and existing Commissioning Record (Record C). Together they establish what logic was generated and attested, who may command which points, and what hardware and program identity were verified on site.
Scope Status: Parked. Scope is frozen and PLC generation sits outside WANT and the active roadmap. When activated, this design lives as an isolated code-generation pack fed by Kyubi's drawing reader.
1. End-to-End Architecture
flowchart TD
 D["Drawing Reader · DEXPI plant topology"] --> M["Normalized plant model and stable point IDs"]
 S["Reviewed control specifications"] --> G
 B["Brownfield exports, shadow observations and engineer annotations"] --> M
 M --> G["kyubi-plcgen · deterministic zero-I/O Rust library"]
 VP["Vendor Data Profile · IEC 61131-3 / PLCopen XML dialect + identity rules"] --> G
 G --> L["IEC 61131-3 ST / PLCopen XML (incl. VDI 2658 state & wrapper join)"]
 G --> I["Decoupled I/O binding declarations"]
 G --> P["Candidate point & policy manifest"]
 L --> C["Vendor toolchain import & build (non-reproducible step)"]
 I --> C
 C --> V["FAT Verification · SIL / HIL harness"]
 P --> V
 V --> T1["Tier 1 · deterministic I/O, wrapper join & takeover scenarios"]
 V --> T2["Tier 2 · external process simulator where required"]
 T1 --> A["Gate A · Record A: Signed Engineering Release (source + build attestation + FAT)"]
 T2 --> A
 A --> PLC["Deploy to controller in IEC 62443 zone (supervisory writes held)"]
 PLC --> R["Read back program identity per vendor profile & as-built bindings"]
 R --> X{"Identity & bindings match Record A?"}
 X -->|Mismatch / Unreadable| Q["Hold controller/points, review diff, revise or re-attest"]
 Q --> C
 X -->|Match| K["SAT & Loop Check · point checkout + local takeover test"]
 A --> H["Gate B · Record B (existing): Signed Approval Policy"]
 P --> H
 K --> REC_C["Record C (existing): Commissioning Record"]
 H --> ACT["Activate commissioned points for site & controller"]
 REC_C --> ACT
 ACT --> W["Kyubi six-stage write gateway"]
 W -->|"Approved command via protocol driver"| PLC
 PLC -->|"Observed state & physical feedback"| SRC["Source packages & collector"]
 SRC --> WAL["Sealed telemetry log"]
 WAL --> E["Rules, history, dashboards & output delivery"]
 W --> AUD["Sealed write log view (accepted / register confirmed / physically reached / uncertain)"]
2. Design, Verification (FAT), and Standards Alignment
Drawing Reader & Plant Model: Reuses Kyubi's drawing reader, plant identities, and adapter contracts. DEXPI supplies process topology; reviewed specifications supply sequences, permissives, timing, and fault fallbacks. On brownfield sites, exported symbols and shadow-observed tags reconcile to stable model IDs; unresolved points remain read-only.
Control Synthesis (kyubi-plcgen): Pure, deterministic, zero-I/O Rust library. Lowers the normalized model, control spec, and Vendor Data Profile into vendor-neutral IEC 61131-3 Structured Text or PLCopen XML, separate I/O binding declarations, and a candidate point manifest. Vendor specifics (dialect quirks, task configs, identity extraction rules) live in data profiles rather than hardcoded product logic.
Brownfield Wrapper & Safety Rule (IEC 61508 / 61511): Generated brownfield logic is strictly additive. The specification must explicitly name the wrapper join point where supervisory commands enter the legacy non-safety control block (e.g., dedicated supervisory command/mode inputs). Hard rule: generated wrapper code never writes to legacy safety symbols and never participates in a safety-instrumented function.
State & Takeover Model (VDI 2658 / MTP): Supervisory, manual, local, and override state transitions follow Module Type Package (VDI 2658) state machine conventions. Local/manual takeover unconditionally wins, clears or suppresses pending supervisory intent, and forces re-handshake before remote writes resume.
FAT Verification (Tier 1 & Tier 2): Maps to Factory Acceptance Testing (FAT). Tier 1 executes deterministic discrete scenarios (normal sequences, wrapper join, local takeover, missing feedback, timeouts) against a software controller (SIL) or physical test controller (HIL). Tier 2 bridges to an external process simulator when analog dynamics are required; Kyubi owns the scenarios and report while the external model provides physics.
3. Governance Records: New vs. Existing
A. Signed Engineering Release (New): Deterministic generated source (.st / PLCopen XML), decoupled I/O binding declarations, vendor profile version, FAT evidence report, operating bounds, recovery release reference, expected program identity, and engineer attestation of the vendor-built binary (compensating for non-reproducible vendor builds).
B. Signed Approval Policy (Existing): Compatible Record A digest, stable point IDs, protocol addresses/types, permitted point owners (Kyubi, other writer such as SCADA, or Handshake), lease rules, allowable bounds, timeouts, and read-back tolerances. Policy edits within Record A's operating bounds do not require regenerating PLC code.
C. Commissioning Record (Existing): Site and controller identity, read-back proof of running program identity and as-built I/O bindings, Site Acceptance Test (SAT) and loop-check results, local takeover verification, activated point set, and commissioning sign-off.
Bidirectional As-Built Reconciliation & Program Identity: Program Identity: Read back using the mechanism declared in the controller's Vendor Data Profile (e.g., application CRC/GUID, project revision register, or runtime metadata). If identity is unreadable or mismatches Record A, affected points (or the entire controller) remain held in shadow until resolved. As-Built Bindings: Kyubi exports intended I/O bindings and imports field-adjusted bindings as a diff linked to the prior revision. Any channel swap, polarity inversion, or scaling change places the affected points on hold until reviewed and verified via SAT loop check.
4. Runtime Execution & Security (IEC 62443)
Telemetry continues uninterrupted across shadow mode, commissioning, and active control. Supervisory writes execute inside IEC 62443 security zones and conduits through Kyubi's existing six-stage write gateway: Request: Capture requested point, value, units, requester, and command ID; resolve against Record C (active commissioned points). Signed Approval: Verify cryptographic authorization and validity window under Record B. Lease & Fence: Confirm active gateway lease and monotonic fence generation/sequence prior to dispatch. Point Ownership & Mode: Enforce point owner (Kyubi / other writer / Handshake), active VDI 2658 remote mode, and commissioned bounds. Local takeover immediately revokes remote write authority. Protocol Driver: Dispatch over the zone-authorized driver endpoint. The controller scan retains local enforcement of interlocks and mode limits. Sealed Write Log View: Map outcome directly onto Kyubi's existing four write-log states—without adding redundant schema fields: accepted — transport/driver accepted the command. register confirmed — controller tag/register updated. physically reached — field feedback confirmed within tolerance and window. uncertain — indeterminate or timed-out observation (while a confirmed failure to reach physical position is recorded as a definite failure, distinct from uncertain).
5. Greenfield vs. Brownfield Lifecycle
Inputs — Greenfield: DEXPI topology + reviewed behavioral specs; I/O starts unbound. Brownfield: Legacy exports/symbols + DEXPI/drawings + read-only shadow observations + engineer annotations.
Generated Output — Greenfield: Full equipment blocks, sequences, VDI 2658 mode logic, supervisory interface, and binding table. Brownfield: Additive supervisory wrappers joined at explicitly approved non-safety interfaces; legacy sequences and safety symbols untouched.
Ownership Setup — Greenfield: Commissioned during SAT with local takeover verification. Brownfield: Proven from legacy logic review, SCADA config, and engineering sign-off (traffic observation alone never establishes ownership).
Activation Gate — Greenfield: Program identity match + FAT (Record A) + Policy (Record B) + SAT loop check (Record C). Brownfield: Same gates, plus shadow-mode coexistence evidence before lifting hold on verified points.
6. Workspace Boundary & Parked Acceptance Criteria
Workspace Hygiene: kyubi-plcgen stays a standalone, zero-I/O Rust crate inside the parked code-generation pack, consuming normalized outputs from the drawing reader. Vendor importers, OPC UA browsers, simulator bridges, and HIL runners remain outside the core library.
First Acceptance Test (When Unparked): Single brownfield valve on a test controller demonstrating four sealed outcomes: Confirmed movement: accepted → register confirmed → physically reached. Refusal after local takeover: VDI 2658 local mode active → gateway refuses/holds write. Command accepted, physical position not reached: accepted + register confirmed, followed by definite physical failure (distinct from uncertain). Channel swap hold: As-built I/O binding mismatch → point held pending SAT loop check.
