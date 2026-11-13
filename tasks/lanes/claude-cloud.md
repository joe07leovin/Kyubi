# Lane: Claude cloud
Branch: `lane/claude-cloud-batch-1`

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
Branch: `lane/claude-cloud-batch-2`, made from the batch 1 branch so its code can be reused;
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
Status: BUILT (4 of 5; 3 eMaint STOPPED, see Result)
Branch: `lane/claude-cloud-batch-3`, made from main at that point. Read-only adapters; no work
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
| 2 | Generic REST / JSON business records | `native-rest-business` | loopback only |
| 3 | eMaint (CMMS) | `native-emaint` | simulator from public documentation; not proven on a real system |
| 4 | SAP equipment, orders, costs (OData) | `native-sap` | simulator from public documentation; not proven on a real system |
| 5 | IBM Maximo (REST / OSLC) | `native-maximo` | simulator from public documentation; not proven on a real system |

For 3-5: cite the public documentation page each request and field comes from; where the
documentation is unclear, leave the field unmapped and say so; never guess a field's meaning.
State "not proven on a real system" in the adapter's README and tutorial.

## Batch 3 Result
1. native-openmaint: BUILT. Native CMDBuild REST v3 reader of cards and workflow instances,
   provisioned session by reference, an expired session (401) fails visibly naming the reference,
   no retry, value never echoed. Answer key: the same records as the Python connector's frozen
   fixtures and its live output run side by side (11 of 12 fields equal; identity and content
   digests equal; `config_digest` differs on purpose because the native settings are a different
   document, and the contract keeps it out of identity and content). Shared business suite 14/14
   unchanged; 22 tests; smoke PASS short/deep. Real-server case `native-openmaint-real` written
   (skipped unless `KYUBI_OPENMAINT_ENDPOINT` and `OPENMAINT_SESSION` are set), not run here.
   The Python connector is unchanged.
2. native-rest-business: BUILT. Any HTTP JSON list API: record array, id and revision by JSON
   pointer (or content revision), paging none / next link (same origin and resource only) /
   page+size / offset+limit, all bounded by policy; header token by `env:` reference only. Field
   table is operator data; unmapped fields stay raw. Reuses the shared reader, HTTP read,
   traversal, outbox and mapping. Suite 14/14 + 11 own tests; smoke PASS short/deep. Loopback only.
3. native-emaint: STOPPED (rule 4 spirit). The public eMaint X4 API v2 reference exists
   (api.x4.emaint.com, a Postman documenter page) but its hosts (api.x4.emaint.com,
   documenter.gw.postman.com, www.emaint.com) are blocked from this sandbox, and search snippets
   document no request body, table or field name; no read request could be implemented honestly.
   Nothing built. Needs those two hosts allowed (or the published collection JSON), then a rebuild.
4. native-sap: BUILT, not proven on a real system. OData V2 read-only snapshots of API_EQUIPMENT
   Equipment, API_MAINTENANCEORDER MaintenanceOrder and MaintOrderActlPlndCostItm
   (P_GLAccountHierarchy)/Set; `$select` of cited fields only; server-driven `__next` paging on the
   same origin and path; Basic or bearer by `env:` reference. Fields cited (citations.json) from
   SAP's published generated clients on npm (SAP Developer License, read as documentation only;
   no SAP code copied or linked: owner to confirm this is acceptable), the Apache-2.0 SAP Cloud
   SDK and SAP pyodata; api.sap.com and help.sap.com were unreachable here, so changes since the
   2022 clients are unverified. Undocumented fields unmapped with reasons. Suite 14/14 (equipment)
   + 7 own tests; smoke PASS short/deep.
5. native-maximo: BUILT, not proven on a real system. Read-only MXAPIASSET over the Maximo REST
   API (lean JSON, oslc.select/orderBy/pageSize/where, nextPage paging checked against pagenum),
   `apikey` header by `env:` reference. Every request and field cited (README, mapping-sources.json)
   from IBM's public Maximo REST API guide, read from its published gh-pages source on GitHub
   because the site and ibm.com/docs were unreachable here. Work orders not built: the guide gives
   no response fields for them. Suite 14/14 + 7 own tests; smoke PASS short/deep.
6. Batch 3b and generic first (rules.md 13): vendors are now profiles over two generic readers.
   OData: crates/native-sap became the generic OData V2 reader `native-odata` (d.results,
   __next on the same origin and path, key predicates, matrix parameters, $select from the
   mapping, Basic/Bearer via kyubi-http-authorization). SAP is the data-only folder
   connectors/native-sap: equipment; maintenance orders on `API_MAINTENANCEORDER;v=2` (default) and
   on the old service ("vendor retiring, since 2023"); cost items on both. SAP fix applied: the
   service path is profile data; the reviewer's SAP Help Portal pages are cited (page titles, no
   deep links) and SystemStatusText noted; the shared path rule allows `;` and `=`, so no gap.
   The shared suite runs once per profile (equipment 14; orders and costs 11 each, the skipped
   cases named with reasons in suite files). 23 tests; all five SAP smoke cases PASS short/deep.
   REST: `native-rest-business` is the one installed package for REST / JSON business systems; its
   settings gained, as data: POST query body template, login step returning a token and server
   address (HTTPS, optional allowlist), plain/reference/Basic headers, accept check, page/offset
   paging with or without a stated position, "more" pointer or total, same-origin next links,
   documented refusal codes with messages. Maximo and Tulip are data-only folders (their crates
   removed; Tulip now reads whole tables by offset). eMaint (`connectors/native-emaint`) is built
   from the reviewer's notes only (https://api.x4.emaint.com/ cited; anything else unmapped; whole
   snapshots sorted on the id) but CANNOT COLLECT: the shared read transport is GET-only and a
   read plan has no body, so its POST /getAnyData is planned and simulated, not sent; its smoke
   case SKIPs naming that gap. The shared suite runs for all four REST profiles from one test
   (57 cases). 71 tests; smoke PASS short/deep for native-rest-business, native-maximo,
   native-tulip; native-emaint SKIP (POST gap). Not proven on a real system: SAP, Maximo, Tulip,
   eMaint. Tulip completion records still not built (no documented endpoint).
   openMAINT keeps its own package only for what its answer key needs: the Python-compatible
   record rewriting (sorted keys, Python escapes and number forms) so identity and content digests
   equal the old connector's, the old connector's exact cursor text, and its strict integer `_id`
   and `_type` per-record checks. Its offset paging and expired-session message could now be a
   profile. Its real-server smoke case now declares the fields every case must (stand-in announces
   KYUBI_OPENMAINT_ENDPOINT); it still skips without that variable.
   One installed generic package serves all its profiles; the profile (settings + mapping) is
   chosen at collection and bound into each record's profile digest.
7. Coupling audit (2026-11-13, items 1-4 of messaging-and-business.md "Coupling audit"):
   - Item 3, one HTTP JSON reader across both lanes. Agreed name: `native-http-json`
     (crates/native-http-json; connectors/native-http-json holds only the package's policy,
     setup form and reference README; connectors/native-rest-business is now only the demo
     profile). The manifest model gives one package exactly one `contract` and one
     `resources` kind, so one installed package cannot be both this business-v1 reader and a
     source-v4 signals source. The one reader is therefore the crate's library
     `native_http_json` (settings model with `{var}` templates, request plan, paging, records
     pointer, header references, Basic, login step, refusals, next-link checks), installed here
     as the business package and used as a library by the signals package. What the other lane
     (`adapters/sql-rest-csv-in`, `native-rest-in`) must change: (1) add
     `native-http-json = { path = "../native-http-json" }` to crates/native-rest-in/Cargo.toml;
     (2) replace its own `endpoint`/`resource`/`token` request building with a settings
     document of this reader's shape (`list_path`, `query`, `headers` with `reference`,
     `paging: none`, optional `login`), parsed by `native_http_json::RestSettings::parse` and
     planned by `native_http_json::plan(&settings, None)`; (3) open the transport with
     `native_http_json::host::connect` (passing a `business_reader::Limits` built from its
     policy; only `http` and `plan` are used) and a resolver over its `CredentialValues`, and
     fetch with `host::fetch` (refusal messages and `accept` checks come with it); (4) keep only
     what is signals-specific in its crate: the pointer-to-channel selection, timestamp,
     source-v4 backend, rating and credential declaration; (5) its README says it is the
     signals entry point of the HTTP JSON reader, and a vendor polled for signals is a
     settings file, not code. Nothing in this branch edits that lane.
   - Item 1, openMAINT is a profile. crates/native-openmaint is removed;
     connectors/native-openmaint is a data-only folder (cards, workflow instances, the laptop
     demo's real settings, mapping, citations, README, record, two smoke cases) over
     `native-http-json`. Offset paging with `start`/`limit`, the path template, the session
     header by `env:` reference, records under `/data`, the `/meta/total` pointer, the accept
     check on `/success`, the sort parameter and the 401/403 messages were already expressible
     and are now settings. What the answer key truly needed, now stated generic choices written
     once in the generic reader (not openMAINT code): (a) `payload: canonical`, re-encoding each
     record with sorted keys, compact separators and Python-compatible text and number forms
     (the old canonical module, moved), so identity and content digests equal the Python
     connector's; (b) a continuation text template (`paging.cursor`, e.g.
     `{"class":"{class}","limit":{limit},"offset":{offset}}`) that is emitted and accepted
     back only exactly, giving the old cursor text; (c) per-answer and per-record `checks`
     (kind, exact value with `{var}`, integer bounds, optional) plus `distinct_identities`,
     giving the strict integer `_id` from 1 and `_type` equal to the class, `/data` an array and
     `/meta` an object. Small generic additions it also used: `{var}` in `entity_kind`,
     query parameters `after_paging`, `endpoint_suffix` (REST v3 only), `--preview`, and a
     missing credential named before any request. The answer-key test moved to
     crates/native-http-json/tests/answer_key.rs and runs over the openMAINT profile: frozen
     fixtures and the live Python connector give equal identity and content digests, plan and
     cursor (7 tests). The Python connector is unchanged.
   - Item 2, OData is profile data. crates/native-odata, connectors/native-odata and its
     tutorial are removed; the five SAP profiles are settings files in connectors/native-sap
     run by `native-http-json`. OData V2 is stated per file: records `/d/results`, next-link
     pointer `/d/__next` with `endpoint_origin` (absolute links only on the endpoint's own
     origin, path exactly the list resource below the endpoint, relative links resolved),
     `select` (`$select` built by the collecting host from the mapping, `except` `__metadata`),
     key predicate and matrix parameter as path templates (`Set(P_GLAccountHierarchy='{hierarchy}')`,
     `API_MAINTENANCEORDER;v=2`) with `double_in_path: "'"`, `status` printed at collection
     ("vendor retiring, since 2023"), and the login style as headers (Basic or Bearer by
     reference, `real-settings-equipment.json`). `/Date()/` needed no code: mapping patterns
     check it. Generic code added once: those five settings and the host-set `endpoint`. OData
     V4 is expressible the same way (`records: "/value"`, `next: "/@odata.nextLink"`); no V4
     profile shipped because none is cited. SAP citations moved to the generic citation shape
     (per settings file and per mapping field; the two unreachable hub pages are marked so).
     The shared suite now runs once per profile part in child runs, skips named with reasons in
     each `profile.json` (`not_expressible`): 10 parts, 128 shared cases (equipment, demo,
     Maximo, Tulip, eMaint, openMAINT 14 each; SAP orders and costs 11 each). Package policy is
     the larger of the two old ones (500 entities per page and outbox, 1000 pages).
   - Item 4, openMAINT's limits are policy data. The generic reader gained one stated choice,
     `policy` in a profile's settings: `page_size {min, max}` and per-variable
     `{max_bytes, pattern}` (anchored regular expression), checked whenever settings are read,
     on top of the package's `policy.toml` budgets. openMAINT's settings state page size 1..200
     and class names `^[A-Za-z_][A-Za-z0-9_]*$` of at most 128 bytes; nothing in code names
     those numbers. The answer-key test checks both bounds and both sides of each.
   - Gaps after items 1-4 (main lane; shared code not edited): (g) eMaint's POST query still
     cannot be sent (shared transport GET-only, read plan has no body), its smoke case SKIPs;
     (c) one-pointer identity (SAP cost items use `__metadata/uri`); (d) plan segments forbid
     `/` and `%`; (a) business manifests cannot declare credentials. Gap (b) no longer forces
     package code: the reader drives the shared traversal with its own read step once, for every
     profile. Not run here: any real openMAINT, SAP, Maximo, Tulip or eMaint; Windows forms.
Gaps for the main lane (shared code not edited):
(g) The shared read transport is GET-only and a read plan has no body: eMaint's POST query cannot
be sent (main-lane decision). (a) Business manifests cannot declare credentials (`validate_credentials` allows Signals and Sink
only): every adapter uses reference setup fields without a declaration.
(b) The shared collect step does not pass the page cursor (or the HTTP status) to the page
decoder: page/offset paging needs the response to state its position; openMAINT drives the shared
traverse with its own read step (about 25 lines that mirror collect) to keep offset paging and the
expired-session status. Passing cursor and status would remove that.
(c) Snapshot identity is one JSON pointer: composite keys (SAP equipment period, nine-part cost
key) cannot be expressed; SAP uses `__metadata/uri` for cost items (contains the host name).
(d) Plan path segments forbid `/` and `%` (SAP hierarchy names with `/` refused); repeated query
names in a next link are refused.
(e) The shared suite's unit/number cases assume such fields exist and arrive as strings: Maximo's
asset has no documented unit field (the case uses a date offset), SAP orders and costs are covered
by package tests.
(f) Shared-helper candidates kept inside packages, to consolidate in one place: next-link checks
(REST, SAP, Maximo), header token or API key from an `env:` reference, small query-string
parsing in simulators, Python-compatible record rewriting (openMAINT).
Could not run here: any real openMAINT, SAP or Maximo system; Windows / PowerShell tutorial steps
(Linux forms run); Docker (none needed). Smoke runs needed `USER` set.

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
Carried from batch 1 (this branch contains batch 1): MQTT in rate, Kafka in skipping. Batch 2
cannot merge before batch 1. Tutorials not yet followed step by step for this batch; do that
at the re-review.
