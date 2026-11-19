# Queue (owner 2026-11-19: never wait; test what is ready, send failures to rework, fix small faults directly)

Updated by the reviewer on every round. Peer review: docs/review/peer-review.md (on
main-work/first-slice-web until it merges).

## Testing now (laptop)
- Combined run on main: part B screens + layout pass, Nexo link fix, stress-findings security
  fix, rules 1A1 fix. Then smoke incl. sealed-link. Pass -> merge; fail -> rework below.

## Test next (in this order)
1. fix/peer-review-p1: F01 (rules read error) and F04 (Ask HTTPS before credential), reviewer's fix.
2. Rules 1A1 crash test alone (hundred_process_kills timeout), if it fails in the combined run.
3. Cloud lanes as they push: main-work/clr-readers, main-work/delivery-adaptive.
4. adapters/sparkplug-in after its Review 1 (crate split), then the live plant test (needs the
   plant password on the laptop).

## Rework (sent back, waiting for a builder)
- adapters/sparkplug-in: Review 1, source role into its own crate native-mqtt-in (peer F10),
  plus peer F11 (replay: uncovered wait, detached task on exit).
- main-work/rules-engine-1a1: speed (13.6 s vs 250 ms, 3.9 GB) as its own round after the
  laptop check.
- Front door hardening (peer F02 review drafts not owned, F03 job admission, F05 cache inputs,
  F06 cache reads whole mapping, F07 tracker loses its stop reason, F12 health shown green
  without evidence): one lane after part B merges.
- Gateway (peer F08 one concrete write driver, F09 command limits are literals), credentials
  (F13 purpose inferred from field names), CLI formatting blind spot (F14): one lane.

## Owner decision needed (morning debate)
- Shared protocol layer (owner 2026-11-19: "one proto through which all traverse"). Splitting
  the Sparkplug source out of kyubi-mqtt meets two rules in architecture.rs (packages may use
  only infrastructure and library-only crates; adapters only core infrastructure). Proposal:
  (1) ONE shared protocol layer every adapter and package goes through: connection and
  reconnect with backoff, TLS and certificates, credentials, bounded buffers and the
  hold-until-sealed handoff, plus the CLR translation; protocol-agnostic, pulled out of the
  adapters that each carry a copy today; named as a tier in architecture.rs, usable by all.
  (2) protocol codecs (Sparkplug protobuf, MQTT topics, OPC UA nodes, Modbus framing) stay
  small library-only crates per family, plugged into the layer through ports, used only by
  their family; never one crate holding every protocol (that would couple them all).
  Work so far: branch wip/sparkplug-split (source moved into native-mqtt-in; not compiled).

## Fixed directly by the reviewer
- Ask live Claude call (merged), Ask provider address/version/beta into the provider file
  (merged), F01 and F04 (fix/peer-review-p1, testing next), part B layout pass (pushed).

## Rules checked first in every review (owner)
Architecture rules unchanged (never widened to pass), no hard-coding, no tight coupling,
reuse of shared parts, Rust guidelines audit. A violation is rework before merge.
