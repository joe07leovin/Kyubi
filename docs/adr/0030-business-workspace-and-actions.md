# ADR 0030: Business systems in the unified terminal and audited return path

> **Current reading (2026-11-08):** F4 catalog plus typed request/review/execution/readback
> coordinator foundation implemented. Earlier pending statements are chronological; Business TUI
> action input, authenticated vendor dispatch and disposable-order end-to-end confirmation
> remain unfinished. Nexo is deferred.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Read-only Business catalog implemented; outbound business actions pending.
- **Date:** 2026-11-04
- **Extends:** ADRs 0022, 0027, 0029.

## Decision

CMMS, CRM and ERP are connection/resource types in the same `kyubi open`
application, alongside protocol sources. They do not get independent permanent
UI commands or get forced into the PLC signal table. Vendor plugins retain their
schemas and capabilities. Existing Configure/Operate/Inspect roles stay intact.

| Tab | Business responsibilities |
|---|---|
| Configure | Instances, resource discovery/selection, poll limits, secret references, reviewed asset links and separately permitted actions |
| Operate | Measured session/poll freshness, traffic, latency, outbox depth, refusals and command outcomes; empty authenticated polls are idle, not failure |
| Inspect | Original sealed business observations and linked command intent/outcome/read-back evidence, fetched in bounded pages |

Resources retain useful structure: assets/work orders, customers/cases, orders/
lines. Capabilities determine available views/actions. Unsupported capabilities
must appear unavailable; no placeholder health, latency or command-success data.
F3 already shows raw business evidence; that is not a complete CMMS workspace.

## Two-way business communication

```text
vendor read adapter → bounded outbox → raw WAL → reviewed projection → Kyubi Host
consumer/TUI command → policy/review → sealed intent → action adapter
                                      → vendor API → sealed outcome
                                      → normal read adapter confirmation
```

Reading a resource never enables updates. Reuse journal engine, lifecycle,
review, ownership and correlation mechanisms from ADR 0022 where their contracts
fit. Do not cram a work-order action into a PLC scalar/SourceChannel target.
Introduce typed business actions at that boundary; vendor drivers map only their
explicitly supported actions, not arbitrary URLs/methods supplied by callers.
No generic HTTP write switch in the read SDK. Authentication/session mechanics
remain distinct from business mutation authorization.

Admission binds actor, connector instance/dataset, external resource ID, action,
parameters, expiry and unique command identity. Local policy and explicit review
apply before durable execution intent. Use vendor revision/ETag preconditions
where supported, and expose lack of conditional/idempotent execution honestly.
A timeout after sending a mutation is uncertain, not automatically safe to retry.
Reconcile/read back before deciding whether another attempt is permitted. A 2xx
response alone is not independent read-back confirmation. Never automatically
approve actions, weaken ontology rules or infer equipment links from names.

For openMAINT first qualify the read resource/API on a real server. Then choose
one documented action on a disposable work order, prove precondition, permissions,
audit, duplicate handling and read-back. CRM/ERP reuse the boundary and provide
their own resource semantics. This ADR enables no vendor writes.

## openMAINT return-path qualification

The local openMAINT 2.4.2 / CMDBuild 4.2.0 demo returned three
`CorrectiveMaint` instances. All were in Assignment. The instance activities
endpoint returned a writable Assignment activity with an instance-specific ID
for each. The instance detail response exposed no obvious version or
modification timestamp field. The probe used the demo administrator, so it
establishes neither least-privilege access nor an atomic write precondition.

The [CMDBuild REST v3 manual](https://www.cmdbuild.org/file/manuali/versione-4.0/cmdbuild_webservicemanual_eng_v40.pdf)
documents updating a process instance with `_activity` and `_advance`.
The activity ID identifies a workflow task. Whether CMDBuild rejects a stale
activity or a concurrent update atomically requires a disposable test.
The manual also documents a separate GET for activity and history evidence.

Qualify Reschedule on a disposable work order in Execution before exposing it
in Business:

1. Capture the exact workflow fields, required inputs and activity ID. Verify
   allowed and denied requests with distinct service accounts.
2. Test a stale activity and two concurrent submissions. If the API cannot
   enforce a precondition atomically, leave unattended execution disabled.
3. Bind one reviewed command to the connector, order, expected activity,
   parameters, expiry and command ID. Seal intent before dispatch and seal the
   outcome. Duplicate delivery must reuse the outcome without another request.
4. Simulate a lost response after dispatch. Record uncertainty and reconcile
   with a fresh observation through the normal read adapter. Link the sealed
   observation to the command and display it in Business alongside the outcome.

## Business action foundation (2026-11-05)

### Live action discovery (2026-11-05)

Authenticated read-only discovery against the healthy local openMAINT 2.4.2 /
CMDBuild 4.2.0 demo returned lookup code `CM-Execution_Back`, labelled
"Reschedule activity". The demo-specific lookup ID is 261336; this is discovery
evidence, not a portable adapter constant or permission to execute it.

The CM-Execution task reports Action, ExecStartDate and ExecEndDate as mandatory
writable fields, alongside optional Outcome, ProcessNotes and Assignee. The
CM-Assignment task permits ExpExecStartDate and reports Action and Site as
mandatory. The existing Execution instance has a start date and no end date.
These metadata flags do not establish which fields the server requires when
advancing the Back action, or prove its resulting workflow state. The action name
indicates a return transition; a direct date update in Execution is not qualified.

Before implementing a mutation, qualify the explicit transition body on a
disposable order, then independently read the resulting task/state through the
normal adapter. Keep changing a planned date and returning a task for rescheduling
as separate capabilities if the vendor workflow requires separate actions. Also
prove stale activity/concurrent-request behavior and least-privilege access.
No work order was changed by this discovery.

`kyubi-command::business` provides a separate business driver port with
dataset/instance/resource ownership, expected observation revision, named action,
bounded exact parameter bytes and the existing single-attempt deadline.
It distinguishes accepted, rejected, precondition failed, uncertain and
definitely not sent outcomes. Accepted still requires independent readback.
The port adds no source write method, vendor transport or new dependency.

Focused adapter tests cover foreign-instance refusal without dispatch, isolated
uncertain outcomes, exact parameters and the existing business payload bound.
The port is data, not an execution permit. Durable execution lifecycle records,
business coordination, process transport, TUI actions and live qualification
remain pending; no production business mutation is enabled.

The existing local Docker demo was healthy after restart. The initial session
request returned a generic error; using the manual's service scope and explicit
session-ID return parameters restored authenticated reads. All three instances
and their activity IDs were read, including the Execution instance. No work order
was changed. Live stale-activity/concurrency/least-privilege tests remain unverified.

The core business action request now binds exact resource/action/parameter bytes,
expected observation revision and the common requester/policy/reason/expiry
context. Only receive time may change on an identical retry. The shared context
validation is also used by scalar requests; their canonical audit bytes remain
unchanged. Driver data can be extracted without carrying policy or actor details
into the vendor port. This is a request contract, not a completed business ledger.

Local business review now reuses the scalar command identity, expiry and separate
approver checks. It requires an exact capability policy, matching connector
profile and raw-WAL resource revision, valid non-deleted content, bounded evidence
age, known disabled kill switch, rate permission and durable-claim permission.
The application must resolve evidence from the verified WAL; caller-created
structs do not establish provenance. Approval still grants no dispatch permit.
Focused refusal tests cover each guard and existing scalar known-answer tests
retain the previous audit encoding. Vendor atomic preconditions, durable
execution lifecycle records and execution wiring remain the next work.

Business request and review evidence now have canonical RecordType 14, with
explicit request and independent observation links. Core known-answer tests use
an independent Python encoder; WAL tests cover close/reopen and replay. Inspect
shows the actor and linked evidence without dumping action parameters. This does
not implement the business coordinator or enable vendor mutation. Existing
scalar command journals must not be repurposed as business ledgers.

The business coordinator now retains bounded request identities, reuses original
receipts for identical deliveries, rejects changed intent and seals each review
once. Reopening validates the hash chain, request references, review transitions,
independent approver, policy and approval time bounds. Historical approvals never
dispatch. Scalar and business coordinators share the same internal journal for
sync-before-receipt, full replay and stopped-on-error/cancellation behavior.
An append whose returned envelope disagrees with the durable head is refused
before updating the in-memory projection. Tests exercise both coordinators,
memory and real-WAL recovery, capacity, malformed history and failed/cancelled
appends.

The business coordinator now supports fresh review plus sealed execution intent,
one resource claim across actions, explicit native outcomes and independent
readback confirmation. Accepted and uncertain outcomes retain ownership; definite
refusal/not-sent releases it. Orphan intents reopen as uncertain and never
dispatch again. Historical approvals do not become execution permits. Normal
readback must match the exact resource/profile, follow the baseline WAL sequence,
be fresh and pass the adapter's pure action matcher. References, revision and
content digests remain in canonical RecordType 15 and Inspect links.

Tests cover competing claims, independent resources, duplicates, failed intent,
malformed readback and physical WAL close/reopen/reconcile/reopen. Runtime
provenance resolution, authentication, bounded driver supervision, openMAINT
atomic-precondition qualification and Business-tab action input remain pending.
The ledger alone enables no vendor transport and establishes no least-privilege
or production deployment qualification.

The gateway library now provides a per-instance business worker. It enforces the
smaller of native timeout and remaining request lifetime, including scheduling
delay before dispatch. Timeout, panic, cancellation or a native uncertain result
quarantines the instance. It never retries or turns acceptance into confirmation.
There is no shared audit lock across its vendor call. Memory fixtures prove
independent workers and cancellation; a real-WAL test seals timeout uncertainty
and verifies retained ownership after reopen. Non-cooperative blocking SDKs may
require process isolation; aborting a task is not proof of vendor cancellation.

This is a reusable runtime primitive, not business intake enabled in the gateway
CLI. Authentication, WAL provenance resolution, bounded admission and active
policy/ownership checks must be composed before a production business call.

The gateway evidence resolver now reads an exact record through the existing
verified WAL reader and checks its raw-log identity, resource and connector
profile. It accepts no caller-supplied observation payload and keeps no new
payload cache. Native WAL tests reject foreign/missing/non-business records,
profile/resource mismatches and damage introduced after opening the reader.
Resolution uses blocking file I/O and belongs on a bounded file worker outside
the audit lock. Freshness/deletion/revision checks remain in policy review;
resolution alone does not establish the newest vendor revision or authenticate
the requester. Business intake and runtime composition remain pending.

Business retention is bounded by both command count and aggregate parameter
bytes. The convenience constructor uses the existing one-payload business byte
bound for the aggregate budget; deployment composition can supply an explicit
nonzero budget through `open_with_parameter_budget`. Exact retries consume no
additional budget. At capacity, admission refuses new requests and keeps prior
receipts. Reopening with a budget below retained history refuses startup rather
than dropping identities; increase the configured budget to reopen safely.
`retained_parameter_bytes` measures parameters only, not total process memory.
Identity strings and other metadata remain bounded by their existing contracts
and the command count. There is no automatic audit deletion or identity eviction.

## Deployment direction, deferred

Location hierarchy and collector assignment are separate. Organisation/continent/
country/site/floor/zone/equipment is configurable; floors/zones need not exist at
every site. Stable collector, dataset and asset identities do not depend on a
Docker container name or a mutable display path. A collector may serve several
zones, or an isolated zone may have its own collector and local WAL.

Later add central fleet registration/configuration and remote selection in the
same TUI; optional regional relays only when deployment needs justify them. A
shared enterprise API need not be polled redundantly by every floor collector.
The current binary is modular but there is no implemented central management
service, global registry or remote TUI control plane. Fleet work remains deferred
until the current business integration/return-path milestones are proven.
