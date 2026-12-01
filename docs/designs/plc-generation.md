Owner's design rev 3, 2026-11-30 — PARKED (scope frozen; not in WANT or roadmap)

Kyubi Target Architecture: PLC Code-Generation Pack (Parked)
Kyubi separates plant observation from plant actuation across two coupled paths. The telemetry path ingests field state into the sealed log for rules, history, and delivery. The control path moves from offline engineering specification to verified program generation, commissioning checkout, and gated live writes.
Three records govern the boundary between design and live execution: a new Signed Engineering Release (Record A) paired with Kyubi's existing Signed Approval Policy (Record B) and existing Commissioning Record (Record C). Together they establish what logic was generated and attested, who may command which points, and what hardware and program identity were verified on site.
Scope Status: Parked. Scope is frozen and PLC generation sits outside WANT and the active roadmap (one line in the parked list of tasks/ROADMAP.md points here). When activated, this design lives as an isolated code-generation pack fed by Kyubi's drawing reader.

Rev 3 changes (each checked against code on 2026-11-30): write-log states are the real ones; Records B and C are named as additions to what exists; the write path is the real send step; VDI 2658 states are mapped to Kyubi's mechanisms; the wrapper safety rule and program identity say how they are proven; generated output is byte-identical; zones, FAT/SAT and OPC UA identity are placed in existing designs.

1. End-to-End Architecture
flowchart TD
 D["Drawing Reader · DEXPI plant topology (kyubi-documents dexpi)"] --> M["Normalized plant model and stable point IDs"]
 S["Reviewed control specifications"] --> G
 B["Brownfield exports, shadow observations and engineer annotations"] --> M
 M --> G["kyubi-plcgen · deterministic zero-I/O Rust library, byte-identical output"]
 VP["Vendor Data Profile · IEC 61131-3 / PLCopen XML dialect + identity rules (data)"] --> G
 G --> L["IEC 61131-3 ST / PLCopen XML (incl. VDI 2658 state & wrapper join)"]
 G --> I["Decoupled I/O binding declarations"]
 G --> P["Candidate point & policy manifest"]
 L --> RD["PLC reader check · no assignment to legacy safety symbols"]
 RD --> C["Vendor toolchain import & build (non-reproducible step)"]
 I --> C
 C --> V["FAT Verification · SIL / HIL harness"]
 P --> V
 V --> T1["Tier 1 · deterministic I/O, wrapper join, safety-symbol & takeover scenarios"]
 V --> T2["Tier 2 · external process simulator where required"]
 T1 --> A["Gate A · Record A: Signed Engineering Release, sealed in the definitions log, signed with security keys (hole 63)"]
 T2 --> A
 A --> PLC["Deploy to controller (transport class still simulator; no live writes)"]
 PLC --> R["Read back program identity per vendor profile & as-built bindings"]
 R --> X{"Identity proven & bindings match Record A?"}
 X -->|"Mismatch / Unreadable / only assumed"| Q["Point stays held, review diff, revise or re-attest (or signed override)"]
 Q --> C
 X -->|Match| K["Commissioning · program check, SAT & loop check, local takeover test, as-built bindings"]
 A --> H["Gate B · Record B (existing): Signed Approval Policy + Record A digest, lease rules, timeouts"]
 P --> H
 K --> REC_C["Record C (existing): Commissioning Record, extended"]
 H --> ACT["Live switch-on: signed transport class simulator → secured (new policy version)"]
 REC_C --> ACT
 ACT --> W["Write path: request → signed approval → send step under the write-log lock"]
 W -->|"Checked command via protocol driver, then read-back"| PLC
 PLC -->|"Observed state & physical feedback"| SRC["Source packages & collector"]
 SRC --> WAL["Sealed telemetry log"]
 WAL --> E["Rules, history, dashboards & output delivery"]
 W --> AUD["Sealed write log (AwaitingReadback / Confirmed / Reached / NotReached / Uncertain / Failed / Refused / Cancelled)"]

2. Design, Verification (FAT), and Standards Alignment
Drawing Reader & Plant Model: Reuses Kyubi's drawing reader, plant identities, and adapter contracts. DEXPI topology comes from the existing reader in crates/kyubi-documents (src/dexpi.rs: equipment, instruments and pipe connections as findings); kyubi-plcgen consumes its normalized output and never parses DEXPI itself. Reviewed specifications supply sequences, permissives, timing, and fault fallbacks. On brownfield sites, exported symbols and shadow-observed tags reconcile to stable model IDs; unresolved points remain read-only.
Control Synthesis (kyubi-plcgen): Pure, deterministic, zero-I/O Rust library. Lowers the normalized model, control spec, and Vendor Data Profile into vendor-neutral IEC 61131-3 Structured Text or PLCopen XML, separate I/O binding declarations, and a candidate point manifest. The same inputs give byte-identical output on every run and on Windows, Linux and macOS (ordered maps, fixed line endings, no clocks, no host paths, no randomness); a test generates twice and on each platform and compares digests, and Record A seals that digest. Vendor specifics (dialect quirks, task configs, identity extraction rules) live in data profiles rather than hardcoded product logic. kyubi-plcgen has no dependency on the gateway, the approval policy or any write package: it produces files, it never commands a plant.
Brownfield Wrapper & Safety Rule (IEC 61508 / 61511): Generated brownfield logic is strictly additive. The specification must explicitly name the wrapper join point where supervisory commands enter the legacy non-safety control block (e.g., dedicated supervisory command/mode inputs). Hard rule: generated wrapper code never writes to legacy safety symbols and never participates in a safety-instrumented function. Proven, not assumed: the generated program is read back through Kyubi's existing PLC reader (crates/kyubi-documents/src/plc; st.rs reads every `target := ...` assignment as a finding on its target, xml.rs the PLCopen XML), and the check fails if any assignment target is a legacy safety symbol. The safety-symbol list is data from the legacy export and engineer annotations, never a list in code. A part of the program the reader cannot read counts as unchecked and blocks like a mismatch. Tier-1 tests: a wrapper that assigns a safety symbol (directly, inside an IF, in XML) is refused; the clean wrapper passes; an unreadable block is refused.
State & Takeover Model (VDI 2658 / MTP): Supervisory, manual, local, and override state transitions follow Module Type Package (VDI 2658) state machine conventions, mapped onto mechanisms Kyubi already has (no new write states):

| VDI 2658 state / mode | Kyubi mechanism |
|---|---|
| Automatic + external (remote) source | Point owner `Handshake` in the signed approval policy (crates/kyubi-security/src/approval/policy.rs:114): the permissive is the module's remote-enabled signal, read fresh within `age_ms` at send |
| Operator / internal (local or manual takeover) | Permissive false: the send step refuses (`Refused(PermissiveOff)`); a write already on its way follows `on_drop` (`cancel`: abandoned, sealed Uncertain because it may have landed; `record`: the drop is written on its receipt) |
| Offline | Permissive false; no write leaves |
| Holding / Held | `Held` trust record in the write log (point held, both values shown on the Writes screen) |
| Unholding (back to remote) | `ReleaseSigned`: one signed approval per approver of the point's class; then a fresh permissive read before any write (the re-handshake) |
| Stopping / Aborting from Kyubi's side | Kill switch: stops all writes at once |
| Execute → Completed | Read-back Confirmed, then Reached or NotReached against the paired process value |

Local/manual takeover unconditionally wins: the controller scan enforces it, and Kyubi only ever sees the permissive drop.
FAT Verification (Tier 1 & Tier 2): Maps to Factory Acceptance Testing (FAT), done before Gate A. Tier 1 executes deterministic discrete scenarios (normal sequences, wrapper join, safety-symbol check, local takeover, missing feedback, timeouts) against a software controller (SIL) or physical test controller (HIL). Tier 2 bridges to an external process simulator when analog dynamics are required; Kyubi owns the scenarios and report while the external model provides physics.

3. Governance Records: New vs. Existing
A. Signed Engineering Release (New): Deterministic generated source (.st / PLCopen XML) and its digest, decoupled I/O binding declarations, vendor profile version, FAT evidence report, operating bounds, recovery release reference, expected program identity, and engineer attestation of the vendor-built binary (compensating for non-reproducible vendor builds). Sealed as a record in the definitions log (crates/kyubi-collector/src/definitions_log.rs). Gate A is signed with the same security-key approval as writes (hole 63, docs/command-gateway.md "Signed approvals and the kill switch"): nothing on the box can sign it.
B. Signed Approval Policy (Existing, ApprovalPolicy in crates/kyubi-security/src/approval/policy.rs:16): already holds people and keys, classes with their approver counts, point owners (Kyubi, other writer such as SCADA, or Handshake) with declared behaviours, and the next-version rule. Additions for this pack: the compatible Record A digest per controller, lease rules, and timeouts per point. Stable point IDs, protocol addresses/types, allowable bounds and read-back tolerances stay where the write path already keeps them. Policy edits within Record A's operating bounds do not require regenerating PLC code.
C. Commissioning Record (Existing, docs/designs/first-real-plc-write.md:167, "Commissioning extended"): already seals the stale-write proof, transport report and pinned certificate, confirmed calibration, program check result (or override), and one held-value write with its read-back timing. Additions for this pack: SAT and loop-check results, local takeover verification, and the as-built I/O bindings with the read-back of running program identity. Commissioning does not switch points live; the signed transport class does (section 4).
Bidirectional As-Built Reconciliation & Program Identity: Program Identity: Read back using the mechanism declared in the controller's Vendor Data Profile (e.g., application CRC/GUID computed by the controller runtime, or project revision metadata). The OPC UA nodes, registers or files that carry identity are vendor-profile data, never addresses in code. Identity is proven only when the controller runtime computes it; a variable the generated program writes about itself counts only as "assumed", since any program can write any value. Unreadable or only-assumed identity blocks like a mismatch (first-real-plc-write.md:161, "unchecked blocks like a mismatch"): the affected points (or the entire controller) stay held unless admins sign an override for them in a new policy version. As-Built Bindings: Kyubi exports intended I/O bindings and imports field-adjusted bindings as a diff linked to the prior revision. Any channel swap, polarity inversion, or scaling change places the affected points on hold until reviewed and verified via SAT loop check.

4. Runtime Execution & Security (IEC 62443)
Telemetry continues uninterrupted across shadow mode, commissioning, and active control. IEC 62443 zones and conduits are tied to the signed transport class (first-real-plc-write.md section 4): `simulator` (loopback, consent) or `secured` (encrypted, signed in, certificate pinned), a signed site setting in a new version of the approval policy; a point's live switch-on is that signed transport class moving it from `simulator` to `secured`, and a policy version moving it back relocks it. Supervisory writes then take Kyubi's existing write path (docs/designs/write-ownership.md, "Built (main-work/hole-31)"):
Request: requested point, value, requester and command ID, sealed in the write log.
Signed Approval: the approvers of the point's class sign under Record B, with their security keys.
Send step, under the write log's lock, in this order: commissioned (a fenced point takes no write until its commissioning is signed); hold (no `Held` point without its `ReleaseSigned`); permissive (Handshake owner, fresh within `age_ms`); compare before write (a fresh read when the reading is older than the age window, one tolerance per point); fence (the tenure's generation and the controller's stale-pair check); approval re-check under the policy then in force; kill switch.
Protocol Driver: Dispatch over the transport class's driver endpoint. The controller scan retains local enforcement of interlocks and mode limits.
Read-back and Sealed Write Log: the outcome is one of Kyubi's existing command states (crates/kyubi-command-contract/src/command_execution.rs:130), without adding schema fields: AwaitingReadback — the server accepted, read-back pending. Confirmed — normal-source read-back confirmed the requested value. Reached — the paired process value came within tolerance. NotReached — read back, but the paired process value did not come within tolerance in time (a definite physical failure). Uncertain — the outcome is unknown; only durable manual-check evidence releases it. Failed — the native operation was definitely not applied. Refused — review refused the request, or a send-step check refused it before anything left (e.g. `PermissiveOff`). Cancelled — requested or approved, never sent, and now never will be.

5. Greenfield vs. Brownfield Lifecycle
Inputs — Greenfield: DEXPI topology + reviewed behavioral specs; I/O starts unbound. Brownfield: Legacy exports/symbols + DEXPI/drawings + read-only shadow observations + engineer annotations.
Generated Output — Greenfield: Full equipment blocks, sequences, VDI 2658 mode logic, supervisory interface, and binding table. Brownfield: Additive supervisory wrappers joined at explicitly approved non-safety interfaces; legacy sequences and safety symbols untouched (proven by the PLC reader check).
Ownership Setup — Greenfield: Commissioned during SAT with local takeover verification. Brownfield: Proven from legacy logic review, SCADA config, and engineering sign-off (traffic observation alone never establishes ownership).
Activation Order — both follow the commissioning order of first-real-plc-write.md:180, with this pack's steps placed in it: FAT and Gate A (Record A) before deployment; then calibration, program check (including program identity and the safety-symbol check), commissioning (SAT, loop check, local takeover test, as-built bindings: Record C), Record B with the Record A digest, the signed transport class, a held-value write, one small step inside `max_step`, its read-back and settle, then the step back. Brownfield: same order, plus shadow-mode coexistence evidence before lifting hold on verified points.

6. Workspace Boundary & Parked Acceptance Criteria
Workspace Hygiene: kyubi-plcgen stays a standalone, zero-I/O Rust crate inside the parked code-generation pack, consuming normalized outputs from the drawing reader (crates/kyubi-documents). It depends on no gateway, security or write crate. Vendor importers, OPC UA browsers, simulator bridges, and HIL runners remain outside the core library.
First Acceptance Test (When Unparked): Single brownfield valve on a test controller demonstrating four sealed outcomes: Confirmed movement: AwaitingReadback → Confirmed → Reached. Refusal after local takeover: VDI 2658 operator/local mode drops the Handshake permissive → the send step refuses and nothing is sent (sealed `Refused(PermissiveOff)`, crates/kyubi-gateway/src/ownership.rs:66); a takeover while the write is on its way with `on_drop: cancel` is sealed Uncertain. Command accepted, physical position not reached: AwaitingReadback → Confirmed → NotReached (a definite physical failure, distinct from Uncertain). Channel swap hold: as-built I/O binding mismatch → point held, no write leaves until SAT loop check and a new commissioning are signed. Plus: generated output digests equal across two runs and on Windows, Linux and macOS; a wrapper assigning a safety symbol is refused by the PLC reader check; identity from a self-written program variable is refused as only assumed.
