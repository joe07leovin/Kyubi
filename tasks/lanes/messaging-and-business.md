# Lane: messaging and business
Branch: `adapters/messaging`

## Batch 1 — messaging out and in (WANT 2a3b and "Ships with")
Status: BRIEF
1-2 are destinations on the sink contract: sent only after the server's own confirmation
(JetStream ack; AMQP publisher confirm), per-key order kept.
3-5 are sources on the source contract for devices and systems that already publish: every
message is kept with its bytes and its own time where it carries one; a lost connection or a
missed sequence is reported as loss; nothing is acknowledged to the far side before it is sealed.
Shared crate allowed: none expected. Do not edit the existing kyubi-mqtt or kyubi-kafka crates.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | NATS JetStream out | `native-nats` | `nats`, exact tag |
| 2 | RabbitMQ out (AMQP 0-9-1) | `native-rabbitmq` | `rabbitmq`, exact tag |
| 3 | MQTT subscribe in (3.1.1) | `native-mqtt-in` | `eclipse-mosquitto:2.0.22` |
| 4 | Sparkplug B subscribe in (births, deaths, sequence gaps as loss) | `native-sparkplug-in` | `eclipse-mosquitto:2.0.22` |
| 5 | Kafka consume in | `native-kafka-in` | `docker.redpanda.com/redpandadata/redpanda:v24.3.18` |

## Result
1.
2.
3.
4.
5.
Could not run here:

## Batch 2 — more out, and the batch 1 brokers in (owner decision 2026-11-13: keep going)
Status: WAITING (starts when batch 1 is BUILT and its pull request is open)
Branch: `adapters/messaging-and-files`, made from the batch 1 branch so its code can be reused;
its own pull request. Same rules as batch 1.
1-3 are destinations on the sink contract; 4-5 are sources on the source contract.
Shared crate allowed: one per broker family if the in and out packages of NATS or of RabbitMQ
share code (connection, credentials); never a second copy (rules.md 11).

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | MongoDB out (one document per sealed record, key = log identity and position) | `native-mongodb` | `mongo`, exact tag |
| 2 | CSV file out (append, a row counts as sent after it is flushed to disk) | `native-csv-out` | none; a temp folder |
| 3 | OpenTelemetry out (OTLP over HTTP, sent only on a 2xx reply) | `native-otlp` | none; loopback only |
| 4 | NATS JetStream consume in | `native-nats-in` | the batch 1 `nats` image |
| 5 | RabbitMQ consume in (AMQP 0-9-1, ack to the broker only after sealing) | `native-rabbitmq-in` | the batch 1 `rabbitmq` image |

## Batch 2 Result
1.
2.
3.
4.
5.
Could not run here:

## Batch 3 — business systems in (WANT 2a3a6b; owner request 2026-11-13)
Status: WAITING (starts only when main-lane task 020 is DONE on main: it supplies the
`template-business` package and the shared business suite; do not start from anything older)
Branch: `adapters/business-systems-in`, made from main at that point. Read-only adapters; no work
orders or other writes. Each is a copy of `template-business` and passes the shared business
suite unchanged, including every field-mismatch case.
The first one is the fix the owner asked for: openMAINT stops depending on the old Python
runner. Port what connectors/python-openmaint already does (CMDBuild REST v3, cards and
workflow instances, provisioned session by reference, an expired session fails visibly) into a
native installed package; its frozen fixtures in connectors/python-openmaint/tests are the
answer key: the same records must come out. Do not delete or change the Python connector.

| # | Adapter | Folder name | Proof available |
|---|---|---|---|
| 1 | openMAINT / CMDBuild (REST v3) | `native-openmaint` | fixtures from the Python connector; a real server on the laptop |
| 2 | Tulip (tables and completion records, public API) | `native-tulip` | simulator from public documentation; not proven on a real system |
| 3 | Generic REST / JSON business records | `native-rest-business` | loopback only |
| 4 | eMaint (CMMS) | `native-emaint` | simulator from public documentation; not proven on a real system |
| 5 | SAP equipment, orders, costs (OData) | `native-sap` | simulator from public documentation; not proven on a real system |

Tulip (added 2026-11-13, owner: most plants he meets run it). Confirm every request and field
against Tulip's public API documentation before writing code; if it cannot be confirmed, stop
that adapter and say so. Its tutorial also shows the other direction with what exists today:
Tulip reading Kyubi's MQTT output, as written steps marked "not proven on a real Tulip".
IBM Maximo moves to the next batch.
For 2, 4 and 5: cite the public documentation page each request and field comes from; where the
documentation is unclear, leave the field unmapped and say so; never guess a field's meaning.
State "not proven on a real system" in the adapter's README and tutorial.

## Batch 3b — Tulip and eMaint (owner 2026-11-13)
Status: BRIEF
Branch: `adapters/business-systems-in` (the batch 3 work, pushed under that name). Batch 3 was
started before Tulip was added; it is next, as described above (`native-tulip`: tables and
completion records, read-only, every request and field confirmed from Tulip's public API
documentation, stop if it cannot be confirmed; tutorial also shows Tulip reading Kyubi's MQTT).
eMaint can now be built (`native-emaint`), from the reviewer's notes below; read on
2026-11-13 from the vendor's public reference, "eMaint X4 API v2", https://api.x4.emaint.com/
(cite that page). Anything not in these notes is unmapped or not built, never guessed.
- Server: per customer. Login returns `serverUrl`; every later call goes there, under `/api/v2`.
  `GET /version` needs no login and answers 2.0.0.
- Login: either HTTP Basic on every request, or `GET /GetLoginToken` with headers `username`,
  `password`, `XT-UserAgent`, answering `{valid, message, token, serverUrl}`; then
  `Authorization: Bearer <token>` with the same `XT-UserAgent`. A token lasts 7 days. User and
  password by `env:` reference only.
- Read: `POST /getAnyData`, JSON body: `table` (for example `WORK`), `columns` (comma-separated
  names), optional `filter` `{logic, filters:[{field, operator, value}]}`, `sortBy`
  `[{field, dir}]`, and paging by `pageNumber` + `pageSize` or `offset` + `count`. Send
  `Accept: application/json`. Answer: `{"valid": true, "message": "", "data": {"<TABLE>": [..]}}`;
  field names upper-case; dates as ISO text.
- Tables and fields seen in the reference's examples only (there is no full list; treat any
  other field as unmapped): work orders `WORK`: WO, WO_TYPE, DATE_WO, ADDDATE, TIME, ADDUSER,
  COMPID, BRIEF_DESC, WORK_DESC, WORKSTATUS, STATTYPE, ASSIGNID. Assets `COMPINFO`: COMPID,
  COMP_DESC, BUILDING, FLR_LEVEL, ROOM_SPCE.
- Not documented, so do not assume: a last-changed field (only ADDDATE, the creation date, is
  shown), a maximum page size, rate limits, how an expired token answers. Read whole snapshots
  with a sort on the id; table, columns and page size are setup data.
- A refused login answers 401 at login and 405 with message "Authentication failure" on data
  calls; 403 is a permission refusal. Treat all three as visible failures naming the reference.
- Writes exist (`/record`, `/records`, `/closeWorkOrder` and others): not used, not built.
Mark it "not proven on a real system".
SAP, checked by the reviewer on 2026-11-13 against SAP Help Portal (S/4HANA Cloud 2608 and
S/4HANA 2025 FPS02; pages under help.sap.com/docs/SAP_S4HANA_CLOUD, "Read Equipment", "Read
Maintenance Order Header", "Maintenance Order (Version 2)"). Add these as citations beside the
package ones:
- Confirmed: the equipment service path, entity set, both keys and all 12 mapped properties;
  the maintenance order path, entity set and key; 12 of 13 order properties; the cost item
  request with P_GLAccountHierarchy and /Set; both are OData V2.
- Fix: the maintenance order service the adapter calls is deprecated (cloud 2308, on-premise
  2023; SAP may switch it off about a year after). Its successor is still OData V2, at
  `/sap/opu/odata/sap/API_MAINTENANCEORDER;v=2`, with the same entities and header properties.
  Make the service path setup data, default to version 2, keep the old path as a stated
  choice for older systems, and say in the README and tutorial which one a site needs.
  The plan path rule that forbids `;` or `=` must not block it (if it does, record the gap).
- `SystemStatusText` is missing from the old service's documentation sample but present in
  version 2 and in SAP's own client; keep it, and note that in citations.
- Not verified: the free sandbox (it answers 401 without a key). Owner to decide on a key.
Generic first (lane rule added 2026-11-13; applies to this batch before merge): SAP, Maximo,
eMaint and Tulip are profiles over generic readers, not four crates. One generic OData V2
reader (d.results, __next, key predicates, /Date()/ values) with SAP equipment, orders (old and
version 2 as two profiles, the old one marked "vendor retiring, since 2023") and costs as
data; Maximo, eMaint and Tulip as profiles of `native-rest-business`, which gains what they
need as stated choices (a POST query body, a login step that returns a token and a server
address, an API-key header, next-link or page / offset paging). Your Result gap (f) is this
same point. openMAINT keeps its own package only for what its answer key truly requires; say
what that is. If a profile cannot express something, name it in Result; do not fork the code.
Result goes under "Batch 3 Result" as item 6.

## Batch 3c — Infor, NetSuite and Autodesk, as profiles (owner 2026-11-13)
Status: WAITING (starts only after "Catch up with main" in tasks/lanes/README.md is done for
`adapters/business-systems-in` and that branch says "caught up")
Branch: `adapters/business-systems-in`. Why: these are common across industry, and context is
only useful if it spans the systems a plant runs.
Rule 13 is the whole batch: each product is a `connectors/<name>` folder of data over the
generic reader already on this branch (`native-http-json`). No new crate and no per-vendor
code. If a product cannot be said as data, add the missing choice to the generic reader once
(a login style, a paging style, a query language in the request) and say what it was in Result.
| # | Product | What to read (read-only) |
|---|---|---|
| 1 | Infor M3, LN, CloudSuite | items, orders, production orders, equipment |
| 2 | Infor EAM | assets, work orders |
| 3 | Oracle NetSuite | items, work orders, purchase and sales orders, assemblies |
| 4 | Autodesk Vault, Construction Cloud, Fusion | documents and drawings with revision, parts lists, which part belongs to which |
First step, before any profile: for each vendor, find out from its public documentation
whether its products share one login and one style of API. Write the answer, with the page it
comes from, at the top of Result. That decides whether a vendor is one profile family or
several; the owner was told this is not yet checked.
For every profile: each request, entity, key, paging and login fact cites the public page it
comes from; where the documentation is unclear the field stays unmapped and is listed; nothing
is guessed. Logins by `env:` reference only. Each profile states the far-side versions it
speaks and any the vendor has announced the end of, with date and page (WANT 2a3a6a). Each
passes the shared business suite against a simulator built from the documentation, and says
"not proven on a real system" in its README and tutorial.
Autodesk is engineering knowledge, not business records: its documents and part structures
arrive as proposals for context (which drawing documents which asset, which parts an asset
has), each showing its source and revision; nothing is added to the model without a person.
Don't: writes of any kind; engine edits; a vendor name in shared code.

## Batch 3 Result
1.
2.
3.
4.
5.
Could not run here:

## Review

### Batch 1 — reviewed 2026-11-13 on the laptop: REDO, not merged (branch at f432e1f)
Passed here: fmt; clippy on the six crates; 46 tests including the unchanged shared suite for
all five; loopback smoke at both depths for NATS, RabbitMQ, Sparkplug in and Kafka in; real
NATS 2.10.22, Sparkplug in on mosquitto 2.0.22 and Kafka in on Redpanda v24.3.18 in Docker at
both depths. Every file is inside the lane's folders; one shared MQTT crate, no copies; no
outside libraries; authors corrected. Tutorials are one per adapter and read well. Volumes
3 -> 3, no containers left.
Fixes before merge:
1. MQTT in does not sustain the rate it declares. Declared 100 values/s; measured 88, 96 and 99
   on the laptop, so `mqtt-in` and `mqtt-in-mosquitto` fail the shared source contract at both
   depths (three runs). The fixture publishes on a 10 ms timer, which Windows stretches. Declare
   a rate with real margin, or drive the fixture so the rate does not depend on timer precision.
2. RabbitMQ fails against the real broker: `native-rabbitmq-broker` ends "deadline elapsed" and
   its log repeats "container ... is not running". The broker itself starts in 7 s with this
   config under the same memory and CPU limits, so the fault is in the fixture or the adapter
   during the run. Find it; the case must PASS on Windows Docker. ANONYMOUS login is still
   unconfirmed against a real 4.x broker.
3. Kafka in skips. It starts at the newest record each time collection starts, so records
   published while Kyubi was stopped are never read and nothing says so. tasks/lanes/README.md
   now says: never skip, repeating is allowed. Keep a position, replay from it, record a gap when
   the records are gone. Also keep record keys (they carry identity for most producers).
For the owner to know (stated honestly by the lane, not faults against the brief): all five
are plaintext only, no TLS, so not for a real plant yet; Kafka in cannot read compressed
batches, which most real topics use, and records each as a gap. Both need a follow-up before
these are sold as ready. The lane's four contract gaps (no sealed confirmation to a source; a
node death widened to the whole source; fixed refusal codes; payload limit not told to the
package) go to the main lane.

### Batch 2 — reviewed 2026-11-13 on the laptop: REDO for one fault, not merged (branch at 7f42a7a)
Passed here: fmt; clippy on the ten new or extended crates; 70 tests including the unchanged
shared suite for all five new adapters and the two batch 1 sinks again; loopback smoke at both
depths for CSV out, OTLP out, MongoDB out, NATS in and RabbitMQ in; real MongoDB 7.0.14 and
real NATS in (nats 2.10.22) in Docker at both depths. Shared code went into three small crates
(AMQP, NATS, source position), no copies. Volumes 3 -> 3, no containers left.
Fix before merge:
1. Both RabbitMQ real-broker cases fail the same way as in batch 1: `rabbitmq-in-broker` and
   `native-rabbitmq-broker` end "deadline elapsed" at both depths. One fault in the shared
   broker fixture or the AMQP code; fixing batch 1 fix 2 should clear both. Re-run both here.
2. Shovel (owner 2026-11-13: plants he meets move data between brokers with RabbitMQ's Shovel
   plugin). After fix 1, add one real-broker smoke case: two brokers, the Shovel plugin on one,
   a shovel between them. RabbitMQ out publishes to the first and the records are counted on
   the second; RabbitMQ in reads from a queue the shovel fills. Shovelled messages carry extra
   headers and can arrive twice after a broken link: both must be handled as the lane rule
   says (never skip, a repeat is recognisable). The tutorial for each RabbitMQ adapter gains a
   short "through a shovel" section. No new adapter and no engine edits.
3. NATS leaf nodes (owner 2026-11-13, from an OT engineer: plants run a small NATS server on
   site joined outward to a central one as a leaf node). One real-server smoke case: a hub and
   a leaf, each with JetStream in its own domain. NATS out publishes at the leaf and the
   records are counted at the hub; NATS in reads at the leaf a stream that lives at the hub.
   Both adapters gain an optional JetStream domain setting (empty = today's behaviour). With
   the link cut and restored nothing is lost and a repeat is recognisable. Each NATS tutorial
   gains a short "on a leaf node" section. No new adapter and no engine edits.
Carried from batch 1 (this branch contains batch 1): MQTT in rate, Kafka in skipping. Batch 2
cannot merge before batch 1. Tutorials not yet followed step by step for this batch; do that
at the re-review.

### Coupling audit, 2026-11-13 (owner: "check what is implemented for tight coupling"; rules.md 13)
Read from the branches, top items verified by the reviewer.
Business systems in (`adapters/business-systems-in`): SAP, Maximo, eMaint and Tulip as profile
folders is right. Before merge:
1. `native-openmaint` is still a vendor crate (about 1,000 lines) for what a REST profile can
   say: offset paging with `start` / `limit`, a path template, a session header, records under
   `/data`, a total pointer, an accept check on `/success`. Make it a profile; put into the
   generic reader, once, only what the answer key truly needs (say what that was).
2. `native-odata` fixes the next-link place (`/d/__next`) and so only speaks OData V2. The
   next-link pointer, the select parameter and the login style are profile data, so V4 is a
   profile, not code. Prefer one generic HTTP JSON reader with OData as profiles of it.
3. One generic HTTP JSON reader across both lanes: `native-rest-in` on the other lane becomes
   a profile of yours. Agree the crate's name in your Result.
4. openMAINT's limits (page size 1..200, name length 128) are policy data.
Messaging and files (`adapters/messaging-and-files`; `adapters/messaging` is contained in it,
so only this one merges), before merge:
5. Names a receiver's owner may want to change are fixed in code in five sinks: message
   headers (`Kyubi-Log`, `Kyubi-Key`), OTLP attributes (`kyubi.sequence` ...), MongoDB document
   fields (`log`, `key`, `kind`, `evidence`), the CSV header. One shared field-naming file
   (the "layout" the database lane is building; use the same idea and say so), shipped
   default equal to today's names.
6. The message-key code is copied five times here and once on main: one shared place.
7. Two Kafka stacks: `native-kafka-in` has its own wire code while main's Kafka destination
   uses a library. Say in Result why, or move to one.
8. NATS stream replicas and storage kind, and the client name, are setup data.
