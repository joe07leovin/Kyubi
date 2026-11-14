# HTTP JSON business records (the generic reader)

`native-http-json` is the one installed package for every business system that
lists records as JSON over HTTP: plain REST APIs, OData services and the
CMDBuild REST API alike. A vendor (or a vendor's version) is a **profile**: a
`connectors/<name>` folder of data over this package, with no crate of its
own. This folder holds only the package's own files: `policy.toml` (budgets),
`setup.toml` (the setup form) and this reference. Today's profiles:

| Folder | What it reads | Proof |
|---|---|---|
| `connectors/native-rest-business` | the package's own loopback demo (`EQ-001`...) | loopback only |
| `connectors/native-maximo` | IBM Maximo assets (`MXAPIASSET`, lean JSON) | simulator from public documentation; not proven on a real system |
| `connectors/native-tulip` | Tulip Table records and table definitions | simulator from Tulip-published material; not proven on a real system |
| `connectors/native-emaint` | eMaint X4 work orders and assets | built from the reviewer's notes; reads with a POST query, which cannot be sent yet (see "Not built"); not proven on a real system |
| `connectors/native-openmaint` | openMAINT / CMDBuild REST v3 cards and workflow instances | records equal to the earlier Python runner's frozen fixtures; a real-server case for the laptop |
| `connectors/native-sap` | SAP equipment, maintenance orders (version 2 and the retiring service) and order cost items, over OData V2 | simulator from public documentation; not proven on a real system |

It sends no write, ever: GET list requests (and, once the shared transport has
one, a POST *query*). Records are snapshots, not complete change history.

## A profile folder

| File | What it holds |
|---|---|
| `profile.json` | which files are the settings, mapping and record fixtures of each part (`entities` for more parts), real-server settings, citations, the simulator's address shape and the shared suite's field mutations (`suite`, with `not_expressible` cases and their reasons) |
| `settings*.json` | the request, paging, login, checks and refusal choices below |
| `real-settings*.json` | the same, with credential headers as `env:` references, for a real server |
| `mapping*.json` | far-side field to neutral name; anything without a row stays raw and is shown `Unmapped` |
| `citations.json` | the public page each request and mapped field comes from |
| `record*.json` | simulator records |
| `smoke.toml`, `README.md` | the profile's own smoke cases and notes |

A new vendor, or a vendor's new version, is a new folder (or a new settings
file) beside the old one. Code is added here only for what no settings file
can say, once, for every profile.

## Stated choices in settings

| Setting | Meaning |
|---|---|
| `profile` | the profile's name, part of the profile digest |
| `status` | the profile's state, printed first at collection (for example `vendor retiring, since 2023`) |
| `scope`, `instance`, `entity_kind` | where the records belong in Kyubi |
| `vars` | named texts used as `{name}` in `list_path`, query values, the body, `entity_kind`, checks, the cursor template and the `records` pointer (escaped as a pointer token there) |
| `method` | `get` (default) or `post` (a POST *query*: the body asks, nothing is changed) |
| `list_path` | path segments below the endpoint; may carry matrix parameters (`Service;v=2`) and key predicates (`Set(Key='{key}')`) |
| `double_in_path` | one character doubled inside variable values placed in the path (string-literal quoting, `'` for OData key predicates) |
| `endpoint_suffix` | text the endpoint must end with (the one API directory a profile speaks) |
| `query` | fixed query parameters; `"after_paging": true` sends one after the page fields |
| `select` | `{param, except}`: the first request carries `param` (for example `$select`) listing exactly the top-level fields the mapping documents, without `except` (for example `__metadata`); the collecting host builds the list from the mapping |
| `body` | JSON body template of a POST query; the pager adds its page fields |
| `records` | JSON pointer to the record array (empty: the root) |
| `identity` | pointer inside each record to its id; kept exactly as sent |
| `revision` | pointer to a native revision; empty: SHA-256 of the record bytes |
| `payload` | `exact` (default: the bytes as sent) or `canonical`: each record re-encoded with sorted keys, compact separators and Python-compatible text and number forms, for records that must equal those of a reader that submitted that form |
| `accept` | `{pointer, equals, message}`: a field every answer must hold (for example `"valid": true`); otherwise the page is refused and the far side's message shown |
| `checks` | `{page: [...], record: [...], distinct_identities}`: each check is `{pointer, kind, equals, min, max, optional}` (`kind`: `integer`, `string`, `boolean`, `object`, `array`; text in `equals` may use `{var}`); an answer breaking one is refused whole; `distinct_identities` refuses an id twice in one answer |
| `policy` | the profile's own limits, data the far side documents: `{page_size: {min, max}, vars: {name: {max_bytes, pattern}}}`; the page size or limit and each named variable (an anchored `^...$` pattern) are checked whenever the settings are read; the package's `policy.toml` budgets still apply on top |
| `paging` | see below |
| `headers` | every request's headers: `{"name","value"}` (plain, never a secret), `{"name","reference","prefix"}` (an `env:NAME` reference, optionally after a word such as `Bearer`) or `{"name","basic":{"user","password"}}` (HTTP Basic from two references) |
| `login` | optional login step: `path`, its own `headers`, `accept`, `token` (pointer; sent afterwards as `Authorization: Bearer`), `server` (pointer to the address every later call goes to), `server_path` (segments below it), `servers` (allowed origins; empty allows any HTTPS origin) |
| `refusals` | `[{status, message, stage}]`: documented refusal codes and what to tell the operator; `stage` is `any`, `login` or `read` |

Only `{name}` with a lower-case name is a placeholder; any other brace is
literal text. `offset`, `limit`, `page` and `size` are reserved for the pager.

Paging (`paging.style`), every walk bounded by `policy.toml` `[traversal] pages`:

| Style | Settings | Ends when |
|---|---|---|
| `none` | - | after one response |
| `next_link` | `next` (pointer to the link), `origin` (allowed origin of absolute links), `endpoint_origin` (absolute links on the endpoint's own origin are allowed) | the link is null, absent or empty; a link to another origin or resource is refused |
| `page` | `page_param`, `size_param`, `size`, `first`, `position` (pointer to the page the answer says it holds; absent: the page asked for), `more` (pointer whose presence says another page exists), `send_first` (false: the first request carries no page number), `place` (`query` or `body`), `cursor` | `more` is absent, or (without `more`) a page has no records |
| `offset` | `offset_param`, `limit_param`, `limit`, `position` (as above), `total` (pointer to a stated total count), `place`, `cursor` | the stated total is reached, or a page has no records |

A next link's query is the whole continuation; its path must be exactly the
list resource below the endpoint (a relative link resolves against the list
request; percent escapes are decoded before comparing). `cursor` is a
continuation text template with exactly one `{page}` / `{offset}` (and
optionally `{size}` / `{limit}` and profile variables): the continuation is
that text and only that exact text is accepted back; without it the
continuation is the bare number. A stated position must equal the one asked
for, a page larger than asked for is refused, and a page that contradicts a
stated total is refused. Without a stated position the package uses the
position it asked for: the decode step is given the cursor that produced the
page.

**OData.** OData is a family of profiles, not code. Version 2 (what the SAP
profiles use): `"records":"/d/results"`, `"paging":{"style":"next_link",
"next":"/d/__next","endpoint_origin":true}`, `"select":{"param":"$select",
"except":["__metadata"]}`, key predicates in `list_path` with
`"double_in_path":"'"`; `/Date(...)/` values are checked by mapping patterns.
Version 4 is expressible the same way (`"records":"/value"`,
`"next":"/@odata.nextLink"`); no V4 profile is shipped because none was cited.

## How a profile runs

```
native-http-json --collect <installed artifact> <endpoint> <settings.json> <mapping.json> <outbox.db> env:<INGRESS_TOKEN>
```

The settings and mapping are read at run time. The host adds the mapping's
SHA-256 (and, with `select`, the select list) to the settings it hands to the
package process, so the profile digest (`config_digest`) covers the settings
(without the delivery address and the endpoint) and the mapping: a changed
profile is a different profile, never a silent edit. Credentials are resolved
by the collecting process only; the package process that plans and decodes
never sees them. A missing credential is named before any request.

**Manifest identity.** One installed package serves every profile. Its
manifest names the generic package and the protocol label
`http-json-records`; it names no vendor. The profile is chosen by the settings
and mapping given to `--collect`, and each profile's digest keeps its records
apart. The shared contract and review rules are unchanged (the reviewed
artifact, its hash and its capability are the same for every profile).

**One reader for both lanes.** A manifest has one contract and one resource
kind, so a signals source cannot be this business package. The reader's
logic is this crate's library (`native_http_json`: settings, plan, paging,
pointers, headers, login, refusals); a signals package uses it as a library
and keeps only its signals contract.

Other commands:

```
--simulate host:port <profile folder> <record.json> [--settings file] [--also records.json]
           [--require header env:NAME] [--require-basic env:USER env:PASSWORD] [--login-require header env:NAME]
--plan <settings.json> [cursor]     print the request a page would send (method, path, query, body)
--sendable <settings.json>          fail when this build cannot send the profile's request
--preview <installed artifact> <endpoint> <settings.json> <mapping.json>   read one page, deliver nothing
--package-manifest artifact hash bytes
```

The simulator is shaped by the profile's own settings (path, method, paging
fields, records pointer, stated positions and totals, accept fields, login
answer), so a profile needs no simulator code. It answers the planned request
only and changes nothing.

## Tests

- `tests/conformance.rs`: the unchanged shared business suite, one child run
  per profile part of every folder with a `profile.json` (no list in code); a
  part's skipped cases are named with reasons in its `not_expressible` data.
- `tests/profiles.rs`: each paging style, policy bounds, references only,
  Maximo's next-page walk, Tulip's offset walk, eMaint's login, body and
  refusals, the login server check, every SAP part read exactly through next
  links, key predicates, `$select` from the mapping, OData next links, one
  manifest for every profile, and every request and mapped field of every
  vendor profile cited.
- `tests/answer_key.rs`: the openMAINT profile against the earlier Python
  connector's frozen fixtures and, with `KYUBI_TEST_PLUGIN_PYTHON`, the live
  connector.

## Not built

- **Sending a POST query.** The body is planned and tested, the simulator
  answers it, and the shared suite runs a POST profile through a test-only
  loopback client. The installed package refuses to send one (`--sendable`
  says so): the shared read transport (`kyubi-ingest-json` `http_read`) sends
  GET only, its POST is internal to ingress delivery, and a read plan
  (`ReadPlan`) has no body. Needs a shared POST read with the same fixed-origin
  rules; reported to the main lane.
- Composite identities (one pointer only), path segments holding `/` or `%`.
- No writes of any kind; no change history; no deletion detection.

## Current-value signal profiles

The same executable also offers `--signals`: bounded read-only GET snapshots,
explicit JSON pointers and optional source timestamps on the source contract.
This is a profile-selected capability; the business record planning, mapping,
paging and collection commands above retain their existing behavior. The
[`native-rest-in` profile](../native-rest-in/README.md) supplies its setup,
budgets, headers and version claims as reviewed data. Package it with
`native-http-json --signals --profile PROFILE --package NEW-DIRECTORY ARTIFACT SHA256 BYTES`.
Installed entry points select `--signals --profile-relative profile.toml`, whose
bytes are inventoried and read through the normal pinned runtime data API.
There is one header resolver, fixed-origin GET transport and JSON mapper for both
capabilities; no second HTTP JSON reader crate is installed.
