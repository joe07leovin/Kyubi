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
Status: BUILT (eMaint built but cannot collect, see Result item 6)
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
Status: BUILT (see Batch 3 Result item 6)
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
Status: BUILT for Autodesk (Vault; Construction Cloud / BIM 360 Docs / Fusion Team documents);
STOPPED for Infor (M3, LN, CloudSuite, EAM), Oracle NetSuite and Fusion part structures (see
Batch 3c Result)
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
8. Caught up with main (2026-11-13, lanes README "Catch up with main before the laptop
   re-check"). Merged origin/main (Cargo.lock: main's, then cargo added this branch's crates;
   tasks/lanes/claude-cloud.md kept deleted, its Batch 3 / 3b text moved here). Item 2: the
   package's policy.toml and setup.toml are now the compiled defaults handed to
   `kyubi_process::data::toml` (the one business loader, as crates/template-business does), and
   the plugin child gets the same reviewed data (`kyubi_process::data::environment()`). Profiles,
   settings, mappings and record fixtures stay run-time files chosen at collection; they are all
   read through one bounded read over the shared `kyubi_fs::read_bounded` (the two private copies
   and the unbounded profile.json read removed); citations are read by tests only; no second
   loader. New test runtime_documents.rs: a replaced setup form is used without a rebuild, a
   malformed policy is refused naming the document. Item 3: `adapter_agnostic` passes. Item 4:
   `kyubi-http-sink` is a destination's POST and has no reader part; main has no Basic/Bearer
   helper, so `kyubi-http-authorization` stays, now marked a shared package library like
   `kyubi-http-sink` (this fixes two `kyubi-connectors` architecture failures that predate the
   merge: unexpected workspace crate, and native-http-json crossing its ports). Item 5:
   tools/smoke/run.py not edited by this branch. fmt, clippy -D warnings and tests pass for
   native-http-json and kyubi-http-authorization; smoke cases as before (eMaint SKIP for the POST
   gap, openMAINT-real SKIP without a server). The generic package declares no business
   presentation (`presentation.toml`, new on main): labels belong to a profile, and the
   declaration is per package, so previews show "Selected resource".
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

## Batch 3c Result
First step: do a vendor's products share one login and one style of API? (read 2026-11-13;
vendor sites docs.infor.com, docs.hexagonppm.com, docs.oracle.com, system.netsuite.com and
aps.autodesk.com are refused by the build sandbox, so the sources are the vendors' own GitHub
repositories, read as documentation only; nothing copied into code)
- Infor: one login, not one API style. Every CloudSuite product is reached through the ION API
  Gateway with OAuth 2.0 (authorization code, implicit, resource owner for backend service
  accounts, SAML bearer); the downloaded `.ionapi` file holds the token URL (`pu`+`ot`), client
  id and secret (`ci`, `cs`) and service-account keys (`saak`, `sask`):
  https://github.com/infor-cloud/ion-api-sdk/blob/478e77c631b3a259e42de9e57072ba46f0b24a74/README.md
  and https://github.com/infor-cloud/xtendm3/blob/7c234e99ce215375eeaea17b7fe42d3f2bac207b/docs/documentation/local-workspace.md
  (both Apache-2.0). Behind it each product has its own style: M3 runs MI program transactions,
  `/M3/m3api-rest/v2/execute/{program}/{transaction}` answering `results[0].records`
  (https://github.com/infor-cloud/m3-h5-sdk/blob/6a89ffca1397e13850900405091df82bc76aad2b/m3-odin/projects/infor-up/m3-odin/src/lib/mi/runtime.ts,
  Apache-2.0); LN has its own OData REST APIs whose Swagger is shown per tenant in API Gateway
  (https://docs.infor.com/ln/2026.x/en-us/lnesolh/lnrestapiag/hro1698236728175.html, seen only
  as a search excerpt); EAM's REST documentation is now published by Hexagon as HxGN EAM, with
  tenant / organization headers and Swagger served per server
  (https://docs.hexagonppm.com/r/en-US/HxGN-EAM-Rest-Web-Services/1264219, search excerpt only).
  So Infor would be one profile family per product, sharing a login style.
- Oracle NetSuite: one product, one login style and one API style. SuiteTalk REST web services
  (record service `/services/rest/record/v1/{type}`, search as SuiteQL `POST /services/rest/query/v1/suiteql`)
  with OAuth 2.0 (client credentials or authorization code; token-based authentication is a
  legacy exception); SOAP gets no new endpoints after 2025.2 and is disabled in 2028.2:
  https://github.com/oracle/netsuite-suitecloud-sdk/blob/25488efa43523be7dccb9fe6bbefdbd8ae7a5806/packages/agent-skills/netsuite-sdf-safe-guide/references/appendices/appendix-suitetalk-rest.md
  and appendix-soap-rest-migration.md beside it, and Oracle's SuiteWorld 2024 Postman collection
  https://github.com/oracle-samples/netsuite-suitecloud-samples/blob/6892219591f25486b4469b34dc514d04e521b3fd/suiteworld-samples/suiteworld2024-code-samples/suitetalk-rest-apis/rest.json
  (both UPL-1.0). One profile family.
- Autodesk: not one. Construction Cloud / BIM 360 Docs projects (called "Forma" projects in
  the current specification) and Fusion Team hubs share one login (APS OAuth 2.0, two- or
  three-legged, `https://developer.api.autodesk.com/authentication/v2/token`) and one API (Data
  Management, JSON:API):
  https://github.com/autodesk-platform-services/aps-sdk-openapi/blob/1e2490246ad3e05c86bc97ca20719054fce54a9e/datamanagement/datamanagement.yaml
  (Apache-2.0). Vault is a per-site server with its own REST style (Vault Data API v2, cursor
  paging) and its own session sign-in, though it also accepts an Autodesk ID three-legged token
  when account mapping is on:
  https://github.com/autodesk-platform-services/vault-data-api-samples/blob/d9f5d653ddda9e9f1837d48860bca4a86451f543/README.md
  (no licence stated). Fusion's part structures are a third style: the Manufacturing Data
  Model API, GraphQL sent by POST to `developer.api.autodesk.com/mfg/graphql`
  (https://aps.autodesk.com/en/docs/mfgdataapi/v2/reference, search excerpt only). So two
  profile families were built (documents; Vault) and Fusion parts stopped.
Per product:
1. Infor M3, LN, CloudSuite, EAM: STOPPED (no read could be cited honestly). Reachable: the
   login (above), M3's request and answer shape (above) and the extension framework docs; not
   reachable: any list transaction or field of items, orders, production orders or equipment
   (M3 MI program documentation, LN OData metadata and EAM Swagger live on docs.infor.com,
   docs.hexagonppm.com or the customer's own tenant / server, all refused here or private).
   Without a documented identity field no profile can be written. Also: the ION token request
   is a POST (password grant), so a token would be given by reference.
2. Oracle NetSuite: STOPPED. Reachable (Oracle, UPL): login style, REST verbs, that a record
   collection GET takes `q`, `limit`, `offset`, that search is `POST /query/v1/suiteql` with a
   `{"q": ...}` body and `limit`, maximum 1,000 results per page, and SuiteQL transaction type
   codes (`SalesOrd`, `PurchOrd`, `WorkOrd`). Not reachable: the response body of a record
   collection or of SuiteQL, and the record fields of items, work orders, purchase and sales
   orders and assemblies (docs.oracle.com and the per-account REST API browser). Collection
   GETs are documented by third parties as returning id stubs only, so full records need
   SuiteQL, a POST read: the known eMaint gap (g). Both reasons stop it.
3. Autodesk Vault: BUILT, `connectors/native-autodesk-vault`, not proven on a real system.
   Reads (GET only, endpoint `.../AutodeskDM/Services/api/vault/v2/`, `endpoint_suffix`
   checked): file versions `vaults/{vault}/file-versions?option[latestOnly]=true&limit=100`,
   item versions `vaults/{vault}/item-versions?...`, one item version's bill of materials
   `vaults/{vault}/item-versions/{item_version}/bill-of-materials` (`itemBomLinks`: which part
   belongs to which, with quantity) and its associated files `.../associated-files` (which file
   documents that item, `Primary` / `Secondary` ...). Paging by `pagination.nextUrl` (paths from
   the server root, same origin and resource only; the BOM is one answer). Every request and
   mapped field cites the Vault Data API specification 2.0.17 by line
   (https://github.com/autodesk-platform-services/vault-data-api-samples/blob/d9f5d653ddda9e9f1837d48860bca4a86451f543/vault-data-api-web-demo/public/Vault%20REST%20Public%20API.yml),
   the repository READMEs and Autodesk's own Power BI sample (citations.json). Unclear fields
   left unmapped and listed (whether `parentItemId` / `childItemId` are master or iteration ids
   is kept as sent; quantity and units stay text). Token: `Authorization: Bearer` from
   `env:VAULT_ACCESS_TOKEN` (a Vault `V:` session or an Autodesk ID token obtained outside Kyubi;
   Vault's sign-in is `POST /sessions` with the password, not sent). Versions: speaks Vault Data
   API v2; no end announced in the cited specification (developer guide unreachable).
   Shared suite: 10 / 9 / 9 / 10 cases; skipped with reasons: no documented required field, id
   format, number-as-text or unit format; no date on item versions and BOM links.
4. Autodesk Construction Cloud / BIM 360 Docs / Fusion Team documents: BUILT,
   `connectors/native-autodesk-docs`, not proven on a real system. One read: `GET {folder}/search`,
   the latest version of every document in a folder tree (`data`: version URN, file name,
   version number, MIME and file type, size, created / modified time and user, the document
   lineage), next page by `links.next.href` (percent-encoded paths, accepted only for that
   folder's search on the endpoint's origin). Cites the Data Management and Authentication
   OpenAPI specifications by line (aps-sdk-openapi commit 1e2490246, Apache-2.0). Token:
   `Authorization: Bearer` from `env:APS_ACCESS_TOKEN` (`data:read`, `data:search`;
   `expires_in: 3599` in every token example; token request is a POST, not sent). Versions:
   `/data/v1` paths, specification 1.0; no end announced in the cited specification. The folder
   URN holds `:`, which the shared transport refuses in a planned path segment, so the folder's
   address is the endpoint and the profile plans only `search`. Shared suite: 12 cases (skips:
   no number written as text, no unit).
5. Autodesk Fusion part structures: STOPPED. The Manufacturing Data Model API is GraphQL over
   POST (gap g) and its reference (aps.autodesk.com) is unreachable here. Fusion Team documents
   are covered by item 4.
Engineering knowledge as proposals: both Autodesk profiles deliver records through the existing
business envelope with source (scope, instance, entity kind such as
`engineering_bom_link_{item_version}` or `engineering_item_file_{item_version}`) and revision
(mapped revision label / version number, plus the byte hash); nothing creates or links a model
asset. Gap (i): the business contract has no record type that is a proposal to link a record to
an asset, and no step where a person accepts it; today the proposal is the record itself.
Generic-reader choices added: none; every product was said with existing settings. Test harness
only: the conformance driver now requires the main part's real credentials on the main part
only (an entity part has no real settings), and the fixture resolver knows the two new
references.
Checks (Linux): fmt --check, clippy -D warnings, native-http-json tests 46 passed (conformance 15
with 15 child runs: All profile parts 178 shared cases passed; profiles 20; answer key 7;
runtime documents 2; unit 2); `adapter_agnostic` 1 passed; `kyubi-connectors` architecture
13 passed, 2 failed, both from main and not touched here (`native-telegraf-in` crosses its ports into `kyubi-push-source`, and `kyubi-push-source` is missing from the expected-crate list); tools/smoke/test_run.py 12 passed. Smoke short and deep: PASS for the five new cases (`native-autodesk-docs`, `native-autodesk-vault-file-versions`, `-item-versions`, `-bom`, `-item-files`) and for the existing `native-rest-business`, `native-maximo`, `native-tulip`, `native-openmaint` and the five SAP cases; `native-emaint` SKIPs for the POST gap as before; `native-openmaint-real` not run (needs the owner's server). Not run: Windows / PowerShell steps, any real Autodesk, Infor or NetSuite system.
Gaps for the main lane (shared code not edited): (g) POST reads, now also NetSuite SuiteQL,
Fusion GraphQL and every vendor token request (Vault sessions, APS, ION); (h) the shared read
transport refuses `:` in a path segment: ids that are URNs (APS folders, items) must sit in the
endpoint, so per-document version history cannot be read by a profile; (i) above; (a)
business manifests still cannot declare credentials; tokens obtained outside Kyubi expire
(APS about an hour) and nothing renews them.
Commits: 3d202fa Autodesk Vault as a profile over the generic HTTP JSON reader; then Autodesk documents as a profile, with this Result.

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

## Laptop re-check 2026-11-13 21:15, `adapters/business-systems-in` 96ac15f: MERGED
No engine edits: one generic reader (`native-http-json`), one small shared piece for HTTP
logins, and each product as a folder of data. Format, lint, tests, the guard and the business
suite pass. Smoke PASS, short and deep: the generic REST profile, openMAINT, Tulip, Maximo and
five SAP cases (equipment, orders and costs, current and retiring versions).
Not working yet, said honestly by the package: eMaint SKIPs. Its profile reads with a POST
query and the shared read transport sends GET only, so nothing is sent. That is one missing
choice in the shared transport (a read may carry a body), to add once, on the main lane.
Not run: `native-openmaint-real`, which needs the owner's own openMAINT containers.
All of these are built from public documentation against simulators: not proven on a real
system.
