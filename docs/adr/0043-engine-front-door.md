# ADR 0043 — One front door, separate engine capabilities

Status: Built contract and simulator, 2026-11-15. Real-engine integration pending.
Follows ADR 0040–0042 and the owner's six-group boundary.

The engine exposes plain types and separate capabilities. Every operation carries
an authenticated Caller; possessing one capability grants no access to another.
Errors are typed. Look reuses the existing Snapshot, Alarm and canonical envelope
bytes, with bounded pages and engine-owned continuation identifiers.

| Group | Capability |
| --- | --- |
| Look | Status, health, lag, alarms, read log; no changes |
| Run | Review/apply start, stop, reload |
| SetUp | Inspect and review/apply connections, adapters, settings, certificates |
| Context | Inspect and review/apply names, mappings, model |
| Act | Review/apply the existing validated command request |
| MoveData | Review/apply export, import, verification |

Every change is review then apply of the reviewed digest. Review is not approval.
The engine must atomically revalidate caller, capability, current state, expiry,
digest and required approvals at apply. Approval references are evidence locations,
not permission. Act must use the existing coordinator and gateway, including signed
policy or independent signers, limits and readback; uncertain commands are never
resent. Missing capabilities return Unsupported. The door creates no acting path.

The engine owns artifacts, reviews, approvals, jobs, progress and audit records.
Long work returns a handle; progress checks enforce caller ownership. Dropping the
door or timing out a call does not cancel accepted engine work. Engine futures must
yield, never block a door thread. A timeout does not establish whether a change
completed and never triggers a retry. The door has no engine shutdown capability.

The guarded HTTP/JSON listener maps identity, checks configurable group grants and
bounds work before dispatch. GET `/health` and `/v1/look`, POST `/v1/look`,
`/v1/jobs/progress`, group `/review` and `/apply`, and setup/context `/inspect` use
these ports. Identity uses existing credential references and bearer validation;
only token hashes are retained. Remote binding requires TLS and login. Addresses,
roles, person budgets, socket/header/body/reply limits and deadlines are settings.
Multiple tokens for one person share rate and concurrency budgets. Fixed person
slots, bounded admission and completed-task reaping prevent attacker-keyed growth.
JSON fields and paths are strict; oversized replies never emit partial evidence.

Every change request and refusal, including malformed transport input, is handed
to the engine without credentials or submitted bodies. Audit admission is immediate
and bounded; failure prevents new change submission. The engine must seal intent
and audit before effects. There is no door audit queue, retry or claim of durability
from admission alone. The door owns only captured boundary policy and bounded
transient admission state; it caches no engine truth or jobs.

Not decided here: real-engine composition, service/process deployment, CLI or web
migration, cloud proxy, production identity provisioning/revocation, durable audit
admission implementation, artifact storage, job retention and API version migration.
The fake proves the reusable Look contract and boundary failure cases; it neither
connects machines nor substitutes for real-engine conformance and command approval.
