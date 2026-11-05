# Concurrent users and command ownership

Status (2026-11-03): shared ownership/replay tests and a real multi-client MQTT →
Docker OPC UA → raw WAL → Kyubi Host confirmation rehearsal pass for the loopback demo.

Two users connect to the same service. They must not each start an independent
write gateway with its own state directory for the same physical target.

## Current evidence

| Situation | Current behavior/evidence |
|---|---|
| A reader follows a writer | Existing WAL reader/writer tests cover published durable rows and detached-reader behavior. |
| A second writer opens the same WAL directory | Existing WAL tests refuse it until the first writer closes. This is a directory lock, not a distributed target lock. |
| Two users submit different command IDs simultaneously | New two-worker tests preserve both requests and actors in a single verified WAL chain; no lost intent. |
| Two deliveries use the same ID and same intent | New concurrent test produces one stored request and one reused receipt. Different gateway receive times do not create a conflict. |
| Same ID, different intent | New concurrent test accepts one and returns Conflict for the other, without overwriting the winner. |
| Two approvers race on one request | New concurrent test seals one review; the other receives that same existing receipt. It does not replace the recorded approver. |
| An audit append is cancelled while another caller waits | New test leaves the coordinator stopped; the waiting caller cannot mutate uncertain state. |
| Two engineers apply different mappings | Existing CSV/XLSX tests guard the stored base digest and refuse stale exports. Legacy exports without a digest remain explicitly unprotected and require acknowledgement. |

The concurrency tests use two Tokio worker threads, a barrier to release callers
together, and a single coordinator over the actual WAL adapter. Cancellation is
tested with a signalled pending log port without sleeps or timing guesses.
These tests are application/storage evidence. The additional real MQTT/Docker
rehearsal below covers broker ACLs and live execution; distributed failover is
not provided.

`CommandCoordinator` needs mutable ownership. The tests serialize its short audit
operations through a mutex. Production intake should use a bounded service-owned
actor/queue; a client disconnect must not cancel the shared audit task. No mutex
or coordinator borrow may be held across a device's network operation. Device
workers must remain independently owned and bounded.

## Execution policy (implemented for the simulator profile)

1. **One authoritative gateway owner per controlled target.** Multiple users
   share it. Multiple independent gateways controlling the same target are
   outside the demo's supported topology. A WAL lock cannot protect a target
   when another gateway uses a different state directory. Active/active control
   would need ownership coordination and effective fencing; it is not provided.
2. **One active command per canonical target.** Resolve trusted device/address
   identity first; do not let aliases create separate leases for one point.
   Default: a different command to a busy target receives an explicit Busy
   refusal, recorded in the audit. Do not silently apply last-writer-wins.
3. **Hold the target claim through confirmation.** A server acceptance response
   does not release it. An uncertain result keeps the target blocked until
   reconciliation or explicit audited resolution. Never release merely because
   the operation timed out; it may already have reached the device.
4. **Persist ownership with execution intent.** Reconstruct outstanding claims
   during WAL replay. An in-memory mutex alone is insufficient across restart.
   A replayed approval is not permission to execute or reacquire a target.
5. **Keep unrelated work moving.** Different targets may progress within bounded
   per-device limits. A failed/slow device must not cancel unrelated workers.
   Shared audit failure intentionally blocks new writes; the read process stays
   separate. Authentication, approvals and live guard checks remain mandatory.
6. **Do not queue delayed actuation implicitly.** If optional queuing is added
   later, it must be bounded, visible and revalidate expiry, policy and fresh
   read evidence before dispatch. Rejecting Busy is the first demo policy.

The real rehearsal publishes pending intents from consumer-a and consumer-c,
then approvals through operator-b. Exactly one primary execution intent is
sealed; the other receives TargetBusy. A separate audited restoration is the
only other native attempt. Duplicate ID retry does not dispatch again. Normal
Source raw records and Kyubi Host confirm the result; raw and write chains verify.
The independent-target and restart/uncertainty cases use deterministic shared
application tests; the real rehearsal does not claim distributed failover or
hardware crash qualification.

## Existing test locations

An orphaned scalar execution can be reconciled by fresh normal-source evidence
after restart. Its stored confirmation also replays on subsequent restarts:
the replay validator accepts that confirmation directly after the original
execution intent, while live confirmation still requires AwaitingReadback or
recovered Uncertain state. This changes no encoding and never reissues a write.
The Windows real-WAL regression covers both restarts and the live-state guard.

- `tools/command-demo/rehearse.py`: real principals, Busy and round trip.
- `crates/kyubi-command/tests/execution.rs`: ownership, replay and independent targets.
- `crates/kyubi-command/tests/concurrency.rs`
- `crates/kyubi-wal/tests/open.rs`: second-writer refusal and reader access.
- `crates/kyubi-wal/tests/reader.rs`: durable publication while writes are active.
- `crates/kyubi-bin/src/mapping_import.rs`: CSV/XLSX two-engineer stale-base tests.

[Command boundaries](command-gateway.md) · [Roadmap](integration-roadmap.md)
