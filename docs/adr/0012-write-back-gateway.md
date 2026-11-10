# ADR 0012: Write-back through a separate gateway

> **Current reading (2026-11-08):** Explicit loopback simulator profile implemented, with
> separate approval and normal-source confirmation. Historical remote kill/production identity
> proposals are not supported by that profile; 0022 and executable guide define limits.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.
> **2026-11-10:** "NCMD is never subscribed" is replaced by [0042](0042-two-way-commands-and-business-packages.md):
> Kokonoe accepts standard commands and forwards them to this gateway as requests.

- **Status:** Loopback simulator gateway and normal-source confirmation implemented and rehearsed
- **Date:** 2026-10-30
- **Milestone:** simulator integration 1–3, 2026-11-03; production identities/fencing remain planned

## Context

Kyubi is read-only (README §1): it never writes to a PLC or any plant
system, and the OPC UA source enforces this three ways (ADR 0008). Some
sites will still ask for writes: a setpoint from an approved recipe, an
acknowledgement, a value from KairOS. If that ever happens, it must not
weaken the read path, and every write must be as traceable as a reading.

## Decision

### Never by Sources or core

- **Sources never write.** OPC UA and Modbus packages are Source-only,
  forever (ADR 0011); their read-only enforcement (no write service in
  the session module, clippy bans, the wire test) stays as it is.
- **Core never writes.** It gains record types and pure rules only (below),
  no write port that a Source could implement.
- **Sinks never write to plant systems** (ADR 0011).

### A separate gateway

Writes go through a **separate write gateway**: its own binary and
package, its own process, its own credentials on the PLC (a different
user from the Source's read-only one), and its own configuration. A site
that does not run it has no write path at all. It enforces, in order:

1. **Allowlist.** Only listed points (device, address) can be written;
   everything else is refused. Empty by default.
2. **Limits.** Per point: type, minimum, maximum, and largest step from
   the current value. A value outside them is refused.
3. **Rate limits.** Per point and per gateway: at most N writes per
   window. Excess requests are refused, never queued.
4. **Approval.** A named person (or a configured rule, per point) approves
   each request before it is executed; the requester cannot approve their
   own request.
5. **Kill switch.** One switch, local to the gateway and also reachable
   remotely, stops all writes immediately; while it is on, every request is
   refused. It fails closed: if its state cannot be read, writes stop.

### Every step sealed

Each request is a chain of sealed records, in its own log (`<edge>/write`,
ADR 0004), each pointing at the one before by `RecordRef`:

```
WriteRequested → WriteApproved → WriteExecuted → WriteConfirmed
                                               ↘ WriteFailed
```

- **WriteRequested:** who, point, value (with its encoding, ADR 0002),
  reason. A refusal by the allowlist, limits, rate limit or kill switch
  is sealed too, as `WriteFailed` with its cause.
- **WriteApproved:** who approved (or which rule), when.
- **WriteExecuted:** the gateway sent it; the server's status code.
- **WriteConfirmed | WriteFailed:** settled by **read-back through the
  Source**: the next reading of that point, from the normal read path,
  shows the value (within a configured tolerance and time) or does not.
  The gateway never trusts its own write's status code alone.

Each record is sealed (synced) before the next step starts: nothing is
executed that was not first requested and approved in the log.

### Record codes

The new record types get their codes in ADR 0002 **when the gateway is
built**, as an amendment, with known-answer fixtures. None are reserved
now.

## Consequences

- The read path keeps its structural guarantee: no Source, and no process
  that runs one, can write.
- Every write is traceable from request to confirmation, with the same
  tamper evidence as a reading.
- A second binary, credential set and audit stream to run and secure.
- Confirmation depends on the point being read; a written point that is
  not subscribed cannot be confirmed, so the gateway requires it.

## Alternatives considered

- **A write method on the Source.** Breaks the read-only enforcement for
  every site, including those that never write.
- **Writes from the API.** The data API is read-only by rule (README §8).
- **Trusting the write's status code.** A PLC can accept a write and
  overwrite it on the next scan; only read-back shows what holds.

## First step (planned 2026-10-30): milestone M9

- **One allowlisted register on a simulator**, nothing else writable.
- **Approval and read-back confirmation**: a write runs only once
  approved, and is confirmed by reading the value back from the device;
  every step sealed as above.
- **The separate gateway process** from the start, with its own
  credentials and configuration; Kyubi's Sources stay read-only.
- The original M9 ordering is superseded by the 2026-11-03 priority update below.

## Open questions

1. Who may approve (roles from KairOS, or the gateway's own list).
2. Whether a confirmed write needs a second approval for critical points.
3. Protocols: OPC UA first; Modbus only if a site needs it.

## Priority update (2026-11-03)

The user prioritised the audited consumer → MQTT → OPC UA return path before
CMMS and Modbus. Follow integration milestones 1–3:
use the existing Docker OPC UA simulator and existing read-only Rust Source,
inspect writable access first, then add the separate opt-in gateway, sealed
command audit and normal-source read-back confirmation. The historical M9
label is not an instruction to defer this behind the CMMS or HTTP milestones.

This was the original roadmap update, implemented for the loopback profile below. Preserve the
approval, allowlist, limits, credentials and audit requirements above. Add
persisted command-ID deduplication, expiry/retained-message checks and explicit
crash uncertainty handling: a write with an unknown outcome is never blindly
replayed. Request/approval durability precedes execution. A read-back proves
an observed value, not physical action or exclusive causation.

## Shared foundation implemented (2026-11-03)

Milestone 1 adds protocol-neutral CommandRequest, CommandPolicy, pure review
rules and Requested/Approved/Rejected audit records in kyubi-core, plus the
Write log kind and additive canonical encoding (ADR 0002 amendment 9). Real
WAL tests prove reopen/verification and that a failed approval flush never
publishes approval. Existing read/verify CLI commands display the audit.

Common policy, identity, audit and lifecycle orchestration belong once in the
shared command engine. A gateway-owned write-driver boundary handles native
address validation and protocol operations; core gains no device-write port,
and Sources remain read-only. OPC UA is the first driver choice, not a domain
restriction. The first value profile is native Int16, independent of protocol.

No network command intake, rate counter, durable execution deduplication,
OPC UA write, confirmation or approval UI is implemented by this foundation.
Those remain milestone 2/3 work. Pure review success is not an execution permit.
See [implementation scope and simulator discovery](../command-gateway.md).

## Reusable application/ports boundary (2026-11-03)

ADR 0022 implements the shared command coordinator and gateway-only write-driver
port. Request/review dedupe survives WAL replay; changed intent is refused and
storage failure or cancelled append stops further mutations. The read process
and Source adapters do not depend on this application layer. Native protocol
adapters will receive only the native operation and deadline, not policy or WAL.

No physical execution is enabled by this step. Native dispatch, persisted
execution intent/outcome, per-device worker containment, MQTT intake and normal
Source confirmation remain implementation work. Historical approval must never
be automatically executed during replay.


## Implemented simulator profile (2026-11-03)

`kyubi-gateway` is a separate opt-in composition root. The protocol-neutral
coordinator owns durable requests, approval, execution claims/outcomes and
confirmation over the existing WAL. MQTT5 transport and one-attempt OPC UA
write adapters remain independent. Source/Kyubi Host/read API cannot depend on write
capabilities; shared namespace/address code is a types-only leaf utility.
Canonical execution code 10 and TargetBusy 19 are specified in ADR 0002,
amendment 10. Historical proposal labels above are not additional record codes.

The exact allowlisted static Int16 simulator target was written and restored
through independent requester/approver broker principals. A competing real
client received TargetBusy with no second attempt, same-ID retry reused the
receipt, live retained input refused, normal-source raw evidence confirmed the
value, and both raw/write WALs verified. Rehearsal: `tools/command-demo/rehearse.py`.

The only exception to separate native user credentials is the explicitly
consented literal-loopback simulator: it uses an independent anonymous/None
session. Secured production writer identities and remote TLS are unsupported.
The local kill file is rechecked before dispatch; it cannot recall a request
already sent. Native timeout includes connection/setup and is bounded/clamped
to expiry. There is no remote kill control in this profile. Per-principal,
gateway and target rate limits, workers, identity capacity and uncertainty
behavior are documented in the [executable guide](../command-gateway.md).
These limitations supersede broader proposed capabilities above.
