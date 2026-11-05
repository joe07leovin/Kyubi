# Integration priorities: audited two-way communication first

Updated: 2026-11-03. Milestones 1–3 are implemented and rehearsed for the
explicit loopback OPC UA simulator profile. One static Int16 write, independent
approval, normal-source confirmation, real competing-user Busy, duplicate
protection, retained rejection and restoration passed; both logs verified.

The common coordinator and WAL stay protocol-neutral. Separate MQTT/native
adapters and a separate gateway composition root keep Sources read-only.
[Runnable guide and production limits](command-gateway.md). Modbus remains deferred.

## Quick milestones

| Priority | Deliverable | Done when |
|---|---|---|
| 1. Command contract and audit | Inspect writable points on the existing Docker OPC UA server; choose one stable simulator target. Define command IDs, approval, limits and sealed command records. | The target is readable through the existing Source and not continuously overwritten by the simulator. Request, approval and refusal records verify in the command WAL; no device write can precede durable authorisation. |
| 2. MQTT → OPC UA | Add the separate command gateway from ADR 0012 with its own MQTT subscription, configuration and identities. Keep policy/audit/lifecycle common; isolate OPC UA writes behind its driver boundary. | A consumer sends an approved command through MQTT and the gateway writes only the allowlisted simulator point. Wrong identity, target, type, range, expiry, retained command, rate-limit breach or kill switch is rejected and audited. |
| 3. Close the loop | Confirm through the normal OPC UA Source → data WAL → Kyubi Host path and publish a correlated result. | The consumer sees the read-back value and command outcome linked by command ID and RecordRefs. Repeated delivery never blindly executes again; timeout, disconnect and crash uncertainty are explicit. |
| 4. Audited live configuration | Extend mapping history to sealed connector/collection/mapping activation, then apply supported changes without restarting `run`. | Actor, old/new revisions and digests, validation, activation/failure and the raw-log boundary are recorded. Invalid changes preserve the old revision; unrelated collection continues. |
| 5. Real CMMS integration | Follow the CMMS roadmap: openMAINT REST → Python connector → durable ingestion → WAL → Kyubi Host, with reviewed equipment links. | A real P-201 work order changes Open → Completed and arrives automatically, preserving history and the documented dedupe guarantees. |
| 6. Integrated demo | Document and rehearse telemetry, audited commands, live configuration and CMMS context on Windows/macOS/Linux. | One walkthrough shows both directions and their audit records, plus bounded failure/recovery checks. Routine data updates require no manual restart. |

Each milestone is independently reviewable. Steps 1–3 take priority over CMMS
installation and connector development; step 4 addresses the existing restart
limitation before expanding the integration demo.

## Two-way flow

```text
Telemetry:
OPC UA simulator → existing read-only Source → data WAL → Kyubi Host → MQTT → consumer

Command:
consumer → MQTT command topic → separate command gateway → OPC UA simulator
                                      │
                                      └→ command WAL: request → approval
                                                          → attempt → outcome

Confirmation:
normal Source read-back → data WAL → Kyubi Host → consumer
                                └→ gateway confirms command and publishes result
```

The gateway reads the confirmed, durable data path; its own OPC UA write
response alone is insufficient. A confirmed value is evidence of read-back,
not proof of physical actuation or causal attribution if other writers exist.
Do not label a synthetic StepUp/random signal as an industrial setpoint: first
prove the selected simulator point supports stable writes. If none does,
record the limitation and add a dedicated writable test point before proceeding.

## Command acceptance rules

- Keep Sources, Kyubi Host publishers and the read-only API out of device writes.
  The gateway is a separate opt-in package/process with separate credentials,
  an empty default allowlist, explicit approval policy and a fail-closed kill
  switch. A requester must not approve their own command.
- Seal command intent and approval before touching the device. Record target,
  value, units/type, requester, approver or approval-rule revision, timestamps,
  expiry, reason and configuration revision. Audit refusals and results too.
  Do not log secrets. Allocate canonical record codes and known answers once
  when implementing, rather than adding an unaudited JSON log beside the WAL.
- Link the command WAL and data WAL by command ID and actual RecordRefs.
  Separate commands/results from telemetry topics, define MQTT ACLs and reject
  retained or expired command messages. No existing Kyubi Host subscription or
  Sparkplug NCMD/DCMD capability is assumed to exist.
- Persist command identity and execution intent before sending a write. A crash
  between device execution and outcome recording leaves an uncertain command:
  reconcile it and require the configured resolution/approval, never blindly
  resend it. MQTT QoS does not make physical writes exactly-once.
- Test successful confirmation, rejection, duplicate delivery, conflicting ID,
  unreachable simulator, read-back mismatch, timeout, audit failure and restart
  recovery. Audit failure prevents new writes; the existing read path continues.
- Equipment, measurement and command-target relationships should be explicit
  and reviewed. Command history can support later ontology proposals; it must
  not silently change ontology rules or write permissions.

## Scope and references

Only simulator writes are in this demo. Real plant writes and CMMS write-back
need separate approved target policies and integration work. The real-vendor CMMS connector remains planned. Shared Python delivery and
optional authenticated local ingress through the existing raw WAL writer are
implemented; see the durable business-ingress guide. Windows native
CI has passed; hardware power-loss qualification remains a separate production
readiness track, not a promise made by this demo.

- [ADR 0012: separate write gateway](adr/0012-write-back-gateway.md)
- [CMMS milestones and record-contract questions](cmms-roadmap.md)
- [ADR 0005: proposed Python ingestion boundary](adr/0005-front-door-and-python-sidecar.md)
- [ADR 0021: Windows durability limits](adr/0021-native-windows-storage.md)

## Concurrent-user gate

[Concurrency evidence and remaining requirements](concurrency.md): admission,
review, durable ownership, Busy and restart uncertainty are tested. The real
Docker rehearsal used consumer-a and consumer-c with one operator approval
principal and produced one active attempt plus one Busy refusal. Active/active
gateways and production fencing are not provided. The next milestone is audited
live configuration, followed by the CMMS adapter.

## Runtime and operations sequence (2026-11-03)

| Next slice | State | Acceptance |
|---|---|---|
| 4a. Audited live mapping | Implemented and locally rehearsed | Two reviewed mapping revisions activate on the same collector; old topics clear; raw markers link imports; rejected fixed-setting changes preserve data flow. |
| 4b. Collection/connector handover | Implemented; native CI pending | Restart only changed device workers, drain their accepted values, record intentional gaps and seal activation/failure boundaries. Unrelated devices continue. Reconcile crashes and stale concurrent revisions. |
| 4c. Operations TUI | Unified Configure/Operate/Inspect implemented; native CI pending | Reusable measured status contract, traffic/latency/backlog with precise units, then Operate and read-only WAL Inspect screens. See [design and gates](operations-tui.md). |
| 5. CMMS connector | Shared HTTP/runtime, durable ingress/outbox implemented locally; real vendor pending | Next: real documented openMAINT access, reviewed links and business Kyubi Host projection; see ADR 0029 and [recovery proof](business-durable-ingress.md). |
| 6. Integrated demo | Pending | Telemetry, audited return path, live configuration, operational inspection and CMMS context across supported operating systems. |

Live mapping, collection and OPC UA connection changes now use [audited source
handover](adr/0024-source-handover.md). Fixed edge/storage/global settings still
require restart. The unified Configure/Operate/Inspect TUI is implemented; native CI remains a release check. The operations mock/reference does not imply existing
traffic/latency instrumentation, quarantine inference or automatic ontology edits.

Rehearse 4a in a new folder (Python environment from the batch demo):

```sh
cargo build -p kyubi-bin
"$HOME/kyubi-demo-python/bin/python" tools/live-config-demo/rehearse.py \
  "$HOME/kyubi-live-config-demo" --binary target/debug/kyubi \
  --python "$HOME/kyubi-demo-python/bin/python"
```

Rehearse 4b in a new isolated folder:

```sh
"$HOME/kyubi-demo-python/bin/python" tools/source-handover-demo/rehearse.py \
  /tmp/kyubi-source-handover-demo --binary target/debug/kyubi \
  --python "$HOME/kyubi-demo-python/bin/python"
```

After milestone 6: measure release CPU/RAM/disk on Raspberry Pi, add WAL retention
and disk budgets, then benchmark lossless sealed-segment compression (Gorilla-style
floating-point/timestamp encoding, integer deltas, dictionaries and general codecs).
Preserve exact bytes/verification, crash recovery and old-log compatibility.
Compression is not implemented and does not replace retention.

## Business scope update (2026-11-04)

OpenMAINT is the selected first vendor. A pinned read adapter is prepared, with
live-server qualification pending. Business resources belong in the existing
Configure/Operate/Inspect TUI. Separately authorized, journaled outbound actions
and read-back confirmation are explicit milestones for CMMS/CRM/ERP; see
[ADR 0030](adr/0030-business-workspace-and-actions.md). Fleet hierarchy and central
management remain a deferred direction, not an implemented cloud deployment.

## Numeric configuration audit remediation

Implemented: [revisioned local policy settings](runtime-settings.md) with F1
Ctrl+G and CLI review/save, history, stale-edit protection and explicit restart
semantics. Queue/timer/byte/freshness/security budgets are injected snapshots.
This does not complete the generic connection wizard or move existing connection
and mapping authority into SQLite. Next connection-workflow work remains separate.
