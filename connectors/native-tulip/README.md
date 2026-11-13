# Tulip Tables, read-only

**Not proven on a real system.** This profile and its simulator were built only
from material Tulip publishes. No request has been sent to a real Tulip
instance. There is no public Tulip container image, so there is no real-server
smoke case.

This folder is a **profile**: data only, over the generic package
`native-rest-business` (see `connectors/native-rest-business/README.md`).
There is no Tulip crate; the requests, paging, field tables and citations
below are all files in this folder.

What it does: reads the records of one Tulip Table (entity kind
`table_record`), or the list of table definitions (entity kind `table`), as a
snapshot, through Kyubi's existing business envelope, outbox and WAL ingress.
It sends GET requests only. It never creates, updates or deletes records or
tables, and it never needs a write scope.

**Completion records are not built.** No endpoint for app completions was
found in anything Tulip publishes that could be read from the build sandbox
(see "Not built" below). Nothing was built from guesses.

## Where the documentation came from

Tulip's own API reference (`support.tulip.co/apidocs`) and
`community.tulip.co` could not be reached from the build sandbox: the sandbox
network refused both names. A web-search summary of the records page agreed
with what is below, but a summary is not the page, so it is cited as
"check against it", never as the only source. Two artefacts that Tulip
publishes were reachable and are the real sources:

| Short name | What it is | Where |
|---|---|---|
| Connector | Tulip's certified Power Platform connector, publisher and stack owner "Tulip Interfaces" (`apiProperties.json`), Swagger 2.0, readme and script | `github.com/microsoft/PowerPlatformConnectors`, `certified-connectors/Tulip`, commit `c5f24b6b` |
| MCP | Tulip's MCP server, Apache-2.0, "every tool audited against the Tulip API specs and server code, and checked live" (CHANGELOG 1.4.0) | `github.com/tulip/tulip-mcp`, commit `f05cd517`; the same commit is the `gitHead` of npm `@tulip/mcp-server` 1.4.0, published by npm user `tulip` |

Every request and field, with its exact source file URL and the wording relied
on, is in [`citations.json`](citations.json). A test fails if a mapped field or
a request has no citation, or is cited only to the unreachable reference.
No code was copied from either source.

## The requests it sends

```
GET {endpoint}[w/{workspace}/]tables/{table_id}/records?offset=N&limit=100   (table_record)
GET {endpoint}[w/{workspace}/]tables?offset=N&limit=100                      (table)
Authorization: Basic base64({API key}:{API secret})     (real-settings.json)
Accept: application/json
```

| Part | What the source says | Source |
|---|---|---|
| `{endpoint}` | `https://{instance}.tulip.co/api/v3/` (`basePath /api/v3`; host template `https://{instance}/api/v3`). | Connector swagger and properties; MCP `env.example` |
| `w/{workspace}/` | Account API keys use `/api/v3/w/{workspaceId}/...`; workspace API keys use no segment. The workspace id is "the part of your Tulip URL after /w/ (usually DEFAULT)". Empty `workspace` means no segment. | MCP `ApiClient.js`, `env.example` |
| `tables/{table_id}/records` | Lists records of a table; scope `tables:read`. | MCP `listTableRecords.json`; Tulip reference (unreachable) |
| `tables` | Lists tables with their column definitions; scope `tables:read`. | MCP `listTables.json`; Connector swagger `GetTables` |
| `limit` | Records: API default 10, at most 100 per request. Tables: 1-100. | MCP `listTableRecords.json`, `tableReads.js`, `listTables.json` |
| Basic auth | Username "The API Key for your Tulip Instance Bot", password "The secret for your Tulip Instance Bot"; `Basic base64(apiKey:apiSecret)`. | Connector properties and swagger; MCP `ApiClient.js` |

| `offset` | Documented beside `limit` for both lists. | MCP `listTableRecords.json`, `listTables.json` |

`sortOptions`, `filters`, `filterAggregator` and `fields` are documented (MCP
`listTableRecords.json`) but not sent; see "Paging".

### Response the package reads

| Field | What the source says | Source |
|---|---|---|
| (root) | A JSON array of records (or of tables). Each item becomes one business record with its exact bytes. Anything else is refused. | MCP `tableReads.js`; Connector swagger `GetTables` |
| `id` | The identity (external id), exactly as sent. | see mapping |

## Paging

`limit` and `offset` are documented, but an answer is only an array: it
carries no offset, total or next link. The generic package now gives its
decode step the cursor that produced each page, so the offset asked for is the
position (settings `paging`: `offset`, `limit` 100, no `position`). The walk
reads `offset=0`, `100`, `200`, ... and ends at the first empty page; a page
larger than asked for is refused. A whole table is read, not only one request.

No sort is sent: the documented default order is oldest first
(`mcp-list-records`). If records are added or deleted while a table is being
read, a record can move across a page boundary and be repeated (recognised by
its id and content) or missed in that pass; the next snapshot sees it.

## Field mapping

Two mappings, both data: [`mapping.json`](mapping.json) for `table_record`,
[`mapping-tables.json`](mapping-tables.json) for `table`.

Table records:

| Tulip field | Neutral name | Required | Format check | What is documented | Source |
|---|---|---|---|---|---|
| `id` | `/id` | yes | no leading or trailing whitespace | Every table's `id` column, string, `unique: true`; "ID is required and must be unique". Free text; Tulip's own client path-encodes it because it may hold `#`, `?`, `/`. | Connector swagger and script; MCP skill |
| `_createdAt` | `/created_at` | yes | W3C date-time, `2026-10-07T17:01:20-04:00`, `Z` and fractional seconds allowed | Built-in timestamp of every record; newest records sort by it descending. | MCP `listTableRecords.json`, `tableReads.js`; Connector readme (format) |
| `_updatedAt` | `/updated_at` | no | as `_createdAt` | Built-in timestamp; an update sets it "to the current time". | Connector swagger; MCP `tableReads.js` |
| `_sequenceNumber` | `/_sequenceNumber` | no | JSON number | Built-in integer. What it counts is not documented, so it keeps its own name. | MCP `listTableRecords.json`, `tableReads.js` |

The `id` pattern is Kyubi's own check, not a documented Tulip format: it only
makes a padded id visible as a format change instead of trimming it.

Table definitions: `id` -> `/id` (required; the `{tableId}` of every table
request), `label` -> `/label` (the table's title), `description` ->
`/description`, `columns` -> `/columns` (array of `name`, `label`,
`description`, `dataType`, `hidden`, `unique`; a column's `name` is the record
key).

### Left unmapped on purpose

- Every record column other than `id`. Columns are each customer's own; their
  meaning is not in Tulip's documentation. They are kept raw and shown as
  `Unmapped` proposals. Review them against the `columns` of the `table`
  entity kind before mapping any in a reviewed copy.
- Table `importFamilyID`, `createdBy`, `createdAt`, `updatedBy`, `updatedAt`,
  `workspaceID`: the connector schema describes each only by repeating its
  name, and no format is given. Kept raw, shown as `Unmapped`.
- Anything else a server adds: kept raw, shown as unmapped. Never guessed.

### Shared suite mutations

The shared business suite runs unchanged against the simulator. The mutations
are data (`suite` in [`profile.json`](profile.json)); they change these
documented fields:

| Case | Mutation |
|---|---|
| unmapped | adds a customer column `quantity` |
| renamed / layout | `_updatedAt` -> `updatedAt` |
| removed | drops `_updatedAt` |
| missing required | drops `_createdAt` (`id` is the identity, so it cannot be the dropped field) |
| changed type | `_sequenceNumber` (a documented integer) sent as text `"1"` |
| date format | `_createdAt` as `10/07/2026 17:01:20` |
| number format | **no numeric field is documented as text**; the case writes the seconds fraction of `_createdAt` with a decimal comma (`...17:01:20,500-04:00`) |
| unit format | **no unit field is documented on a record**; the case writes `_createdAt`'s UTC offset as a zone name (`... EDT`) |
| empty | `_updatedAt` = `""` |
| reformatted id | `id` with a leading space (`" WO-1001"`), kept exactly and shown as a format change |
| two systems | a second instance with another `_updatedAt` |

## Settings

[`settings.json`](settings.json) (records) and
[`settings-tables.json`](settings-tables.json) (tables) are the simulator
demos; [`real-settings.json`](real-settings.json) is the records read with
HTTP Basic for a real instance. Every choice is a generic setting of
`native-rest-business`:

| Setting | Value here |
|---|---|
| `vars` | `table_id` (`T1` in the demo) |
| `list_path` | `["tables","{table_id}","records"]` or `["tables"]`; for an account API key put `"w","<workspace>"` first (usually `DEFAULT`) |
| `records`, `identity` | the root array, `/id` |
| `paging` | `offset`, `limit` 100 (the documented maximum per request) |
| `headers` | `Accept: application/json`; in `real-settings.json` also Basic |
| `refusals` | 401 and 403, with what to check |

The shared transport escapes each path segment, so a table id cannot change
which resource is read.

**Use one `scope` per table.** Record ids are unique only within their table;
two tables can both hold `WO-1001`. The scope is what keeps their records
apart.

## Credentials

The API key and secret are named only by reference, in `real-settings.json`:
`{"name":"Authorization","basic":{"user":"env:TULIP_API_KEY","password":"env:TULIP_API_SECRET"}}`.
They are resolved in the collecting process and sent as HTTP Basic (RFC 7617,
shared `kyubi-http-authorization`). The key needs only `tables:read`. A key
holding `:` is refused.

A wrong, revoked or expired key gets an HTTP error status (the simulator
answers 401; the real status was not readable). Collection stops and prints
the profile's explanation (`HTTP 401: Tulip refused the API key and secret
... tables:read scope`). Nothing is retried and nothing is marked sent.

Known gap: business manifests cannot declare credentials yet, so the
references are checked only as `provider:name` references in settings.

## Versions

Responses announce no API version, so none is declared. The documented base
path is `/api/v3` ("Tulip API 3.0" per the search summary of Tulip's
reference). The installed package declares only its generic protocol label
`rest-json-records`; the settings name this profile `native-tulip/table-records`
or `native-tulip/tables`. Tulip's newer per-entity APIs
(`/api/{namespace}/v1/...`) are not used; one would be a new settings file.

## Not built

- **Completion records (app completions).** Neither Tulip's MCP server (71
  tools, none for completions) nor its Power Platform connector has a
  completions endpoint, and Tulip's API reference and community forum could
  not be read. A web search found only a forum thread asking for API access to
  completions. Stopped, as the brief requires.
- Saved table queries, aggregations, linked records, `fields` selection.

## Limits

- Snapshot only; not complete change history, no deletions seen.
- Paging by offset without a sort (above).
- Only HTTP Basic with an API key and secret.

## Run it

See the tutorial: `docs/tutorials/adapter-native-tulip.md`.

```
native-rest-business --simulate 127.0.0.1:PORT connectors/native-tulip record.json [--settings settings-tables.json] [--require-basic env:KEY env:SECRET]
native-rest-business --collect installed-artifact endpoint connectors/native-tulip/real-settings.json connectors/native-tulip/mapping.json outbox.db env:INGRESS_TOKEN
```
