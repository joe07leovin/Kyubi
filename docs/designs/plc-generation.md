Owner's design, 2026-11-30, under review

Here is the updated Kyubi architecture with the three edge cases resolved: explicit application identity verification, clear wrapper vs. legacy state/takeover rules, and distinct command vs. physical read-back outcome states in the sealed log.
1. Edge Case Fixes
* Application Identity Verification (Catching Unversioned / Online Edits)
  * A symbol table or tag export alone cannot prove which compiled program is executing on the controller.
  * Bind Record A (Signed Engineering Release) to an explicit Controller Application Identity (such as the CODESYS application GUID/CRC/project revision exposed via runtime metadata or a dedicated read-only status variable/OPC UA node).
  * Before commissioning or enabling writes, Kyubi reads back both the application identity and the as-built I/O bindings. If application identity mismatches—or if an identity cannot be reliably read—the controller and its points remain held/in shadow until reconciled.
* Brownfield Wrapper vs. Legacy State & Takeover Rules
  * For brownfield control (starting with the single-valve acceptance case), generated wrapper blocks are additive and never overwrite legacy safety, manual/local mode bits, or existing sequence logic.
  * Signal boundaries: The wrapper reads legacy position/limit feedback and mode state through explicit mapped inputs, applies supervisory bounds/rate limits, and exposes dedicated wrapper command/mode request tags.
  * Local takeover: When the valve or controller enters manual/local mode or a local interlock triggers, the wrapper immediately yields supervisory control, suppresses or clears pending remote intent, and requires an explicit re-enable/handshake before Kyubi can drive it again.
* Read-Back Outcomes vs. Gateway Stages (Stage 6 Precision)
  * Stage 6 records both the protocol/driver result and the physical/process feedback result as separate structured fields in the sealed log rather than collapsing them into one boolean status.
  * Explicitly log the four distinct outcomes: CommandAccepted — transport/protocol accepted the write request. RegisterUpdated — target PLC tag/register reflected the written value. PhysicalResponseConfirmed — field feedback (e.g., valve limit/position/flow) moved within tolerance and window. OutcomeUnknown — timeout, read-back failure, or ambiguous state (held/flagged for operator review; never silently retried as success).
2. Updated End-to-End Architecture
flowchart TD
 D["DEXPI plant topology"] --> M["Normalized plant model and stable point IDs"]
 S["Reviewed control specifications"] --> G
 B["Brownfield exports, read-only observations and engineer annotations"] --> M
 M --> G["kyubi-plcgen · deterministic Rust library"]
 G --> L["CODESYS V3 Structured Text (incl. wrapper & takeover logic)"]
 G --> I["Separate I/O binding declarations"]
 G --> P["Candidate point and runtime policy manifest"]
 L --> C["CODESYS import and target build (emits app identity)"]
 I --> C
 C --> V["Verify target application & wrapper behavior"]
 P --> V
 V --> T1["Tier 1 · deterministic I/O & takeover scenarios"]
 V --> T2["Tier 2 · external process simulator where required"]
 T1 --> A["Gate A · engineer signs release + app identity + evidence"]
 T2 --> A
 A --> PLC["Deploy to identified controller with supervisory writes held"]
 PLC --> R["Read back app identity and as-built bindings"]
 R --> X{"App identity & bindings match release?"}
 X -->|Mismatch / Unverified| Q["Hold controller/points, review diff, revise or re-sign"]
 Q --> C
 X -->|Match| K["Point-by-point checkout & local takeover test"]
 A --> H["Gate B · sign compatible runtime policy"]
 P --> H
 K --> ACT["Activate verified points for site and controller"]
 H --> ACT
 ACT --> W["Kyubi six-stage write gateway"]
 W -->|"Approved command via protocol driver"| PLC
 PLC -->|"Observed state & physical feedback"| SRC["Source packages and collector"]
 SRC --> WAL["Sealed telemetry log"]
 WAL --> E["Rules, history, dashboards and output delivery"]
 W --> AUD["Sealed write & staged read-back log (accepted / updated / confirmed / unknown)"]
3. Records, Runtime Contract, and Acceptance Check
* Record A — Signed Engineering Release: Digests of .st code, I/O binding declarations, deployable application artifact, expected controller application identity, HIL/SIL report, operating bounds, and recovery release.
* Record B — Signed Runtime Policy: Compatible Record A digest, point IDs, protocol addresses/types, permitted owners (Kyubi, SCADA, Shared/Handshake), local-takeover/lease rules, bounds, timeouts, and read-back tolerances.
* Record C — Site Activation Record: Site/controller ID, verified as-built application identity and binding revision, approved Record B digest, checkout + local takeover results, and active point set. Unverified or mismatched points stay in shadow/hold.
* First Acceptance Case (Single Brownfield Valve): Deploy wrapper, sign Records A and B, verify application identity and bindings, activate the point, and capture all four sealed outcomes in evidence: Confirmed movement (CommandAccepted → RegisterUpdated → PhysicalResponseConfirmed). Refusal after local takeover (local/manual mode active → write rejected/held). Accepted command with missing feedback (CommandAccepted + RegisterUpdated, but valve position stays unchanged past timeout → logged as PhysicalResponseConfirmed failed / OutcomeUnknown). Channel swap hold (as-built binding mismatch → point placed on hold pending checkout).
Development remains paused with this baseline in place.
