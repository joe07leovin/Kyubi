# IBM Maximo assets (REST / OSLC), read-only

**Not proven on a real system.** This package and its simulator were built only
from IBM's public *Maximo REST API Guide*. No request has been sent to a real
Maximo or MAS Manage server. There is no public Maximo container image, so there
is no real-server smoke case.

What it does: reads asset records from the `MXAPIASSET` object structure as a
snapshot, page by page, through Kyubi's existing business envelope, outbox and
WAL ingress. It sends GET requests only. It never creates, updates, deletes,
runs actions, changes statuses or touches work orders.

## Where the documentation came from

All citations are pages of the IBM Maximo REST API Guide,
<https://ibm-maximo-dev.github.io/maximo-restapi-documentation/>. The site
itself could not be reached from the build sandbox. Its published copy was read
from the `gh-pages` branch of `github.com/ibm-maximo-dev/maximo-restapi-documentation`
(commit `e6ddeac5`, page footer "Last updated August 7, 2026"). `ibm.com/docs`
was refused by the sandbox network, so nothing here comes from it.

| Short name | Page |
|---|---|
| Overview | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/overview/overview/ |
| Selecting | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/query/selecting/ |
| Filtering | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/query/filtering/ |
| Sorting and paging | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/query/sort_and_paging/ |
| Authentication | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/authentication/auth/ |
| API Keys | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/authentication/apikey/ |
| Create and update | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/crud/create_and_update/ |
| Sync | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/crud/sync/ |
| Attachments | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/attachment/attachment/ |
| Saved query | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/query/savedquery/ |
| File export | https://ibm-maximo-dev.github.io/maximo-restapi-documentation/file/export/ |

## The one request it sends

```
GET {endpoint}{route}/os/mxapiasset?lean=1
    &oslc.select=assetnum,siteid,description,location,status,changedate
    &oslc.orderBy=+siteid,+assetnum
    &oslc.pageSize={page_size}
    [&oslc.where={where}]
    [&pageno={n}]
apikey: {value of the referenced key}      (only when a key reference is set)
```

| Part | What the guide says | Page |
|---|---|---|
| `{endpoint}` | The Maximo context directory, e.g. `https://host/maximo/`. Examples use `/maximo/oslc/...`. | Selecting |
| `{route}` = `oslc` | The OSLC servlet path used in every example (`/oslc/os/mxapiasset`). | Selecting |
| `{route}` = `api` | A `/api` mapping to the same servlet, for API-key calls when the app server protects `/oslc`. | API Keys |
| `os/mxapiasset` | The MXAPIASSET object structure, based on the ASSET MBO; a collection URI. | Selecting |
| `lean=1` | JSON with no namespaces; recommended on every request. | Overview |
| `oslc.select` | The attributes to fetch. `href`, `_rowstamp` and `status_description` come along by themselves. | Selecting |
| `oslc.orderBy` | `+`/`-` prefixed persistent attributes. "There is no default sort order", so paging without it is not stable. | Sorting and paging |
| `oslc.pageSize` | The maximum records per page. Above `mxe.oslc.maxpagesize` the request fails. Capped here at the package's page budget (100). | Sorting and paging |
| `oslc.where` | Optional filter, passed through unchanged; maps to Maximo QBE. Empty means none. | Filtering |
| `pageno` | Seen only inside `responseInfo.nextPage.href` (e.g. `?pageno=2&...`). The guide describes the link, not the parameter. | Selecting |
| `apikey` header | Recommended over the query parameter "for security reasons". The key acts as its Maximo user. | API Keys |

### Response the package reads

| Field | What the guide says | Page |
|---|---|---|
| `member` | The records, an array. Each one becomes one business record with its exact bytes. | Selecting |
| `responseInfo.nextPage.href` | The URL for the next page, present only if there is one. Only its `pageno` value is kept. The link's host is never followed. | Selecting |
| `responseInfo.pagenum` | The current page number. The next link must say `pageno = pagenum + 1`, otherwise the page is refused. | Selecting |
| `responseInfo.href`, `previousPage`, `totalCount`, `totalPages` | Documented; not used. | Selecting |

The record identity (external id) is the record's `href`, exactly as sent.
The guide says the rest id inside it "is not the unique id for the Mbo"; it is
generated from the primary-key values (Create and update). The package never
decodes it.

## Field mapping

The mapping is data: [`mapping.json`](mapping.json). Each rule's citation and
the exact documented wording sit next to it in
[`mapping-sources.json`](mapping-sources.json). A test fails if a rule has no
citation.

| Maximo field | Neutral name | Required | Format check | What is documented | Page |
|---|---|---|---|---|---|
| `href` | `/id` | yes | URL ending `/oslc/os/mxapiasset/{rest id}` | Link to the record's details | Selecting; Create and update; API Keys |
| `_rowstamp` | `/rowstamp` | yes | digits | "used for handling dirty updates" | Selecting |
| `assetnum` | `/key/assetnum` | yes | none | Posted with siteid to identify a record by primary keys | Selecting; Sync |
| `siteid` | `/key/siteid` | yes | none | As above | Sync; File export |
| `description` | `/description` | no | none | Selected attribute; meaning beyond the name not defined | Selecting |
| `location` | `/location` | no | none | Attribute (not the relation of the same name) | Selecting |
| `status` | `/status` | no | none | Domain-bound attribute, external value | Selecting |
| `status_description` | `/status_description` | no | none | Synonymdomain description in the user's language | Selecting |
| `changedate` | `/changedate` | no | ISO with offset, `1999-03-31T16:53:00-05:00` | Returned by GET of an asset; timeline attribute of a query template. What change it records is not defined. | Attachments; Saved query; Filtering |

Where the guide does not define what a field means, the neutral name is the
Maximo name itself. Nothing is renamed into a meaning the guide does not give.

### Left unmapped on purpose

- `*_collectionref` links: documented as links to child collections, but which
  children appear depends on the object structure's configuration. A real server
  sends several on every record (the guide's own example shows seven). They are
  kept raw and shown as `Unmapped` proposals. The simulator does not send them.
- `_imagelibref`: an image document link, not record data.
- Anything else a server adds: kept raw and shown as unmapped. Never guessed.
- Null attributes are left out by the server by default (`_dropnulls`). An
  absent optional field shows as `Missing`; nothing is filled in.

### Shared suite mutations

The shared business suite runs unchanged against the simulator. The package's
fixture changes these documented fields:

| Case | Mutation |
|---|---|
| unmapped | adds `new_note` |
| renamed / layout | `description` -> `new_description` |
| removed | drops `description` |
| missing required | drops `siteid` |
| changed type | `description` becomes a number |
| date format | `changedate` as `30/01/2005 12:34:01` |
| number format | `_rowstamp` as `36,654` (the only documented number sent as a string; real numbers such as meter values are JSON numbers, and a localised number in a string field would be refused as `Type`) |
| unit format | **no unit field is documented on the asset record**; the case changes `changedate`'s UTC offset to a zone name (`... EST`). The only documented unit (`measureunitid`) is on the asset meter child, which this package does not read |
| empty | `description` = `""` |
| reformatted id | `href` with `/api/` instead of `/oslc/`: documented to happen when `x-public-uri` names the `/api` route (API Keys) |
| two systems | a second instance with another `description` |

## Settings

[`settings.json`](settings.json): `scope`, `instance`, `entity_kind` (`asset`
only), `route` (`oslc` or `api`), `page_size` (1-100, as text) and `where`
(an `oslc.where` clause, or empty).

## Credentials

The API key is named only by reference, as the setup field `apikey`
(`env:MAXIMO_APIKEY` style); the value is resolved in the collecting process
and sent as the `apikey` header, marked sensitive. The guide: MAS Manage
supports API keys and SAML only; native `maxauth` and BASIC login are
"Unsupported for MAS Manage" (Authentication). This package implements API keys
only.

Known gap: Business manifests cannot declare credentials yet, so the field is a
`reference` setup field without a credential declaration. A wrong, revoked or
expired key gets an HTTP error status (the simulator answers 401; the real status is not documented) and the collection fails visibly with
`business source page could not be acquired or decoded`. Nothing is marked
sent.

## Versions

The server announces no API version in these responses, so none is declared.
The guide says these REST/JSON APIs are in Maximo 7.6.0.2 and later and share
their code with the OSLC APIs (Overview). The protocol label
`maximo-os-lean-json` names only the request shape implemented here.

## Limits and what is not implemented

- Snapshot only; not complete change history, no deletions seen.
- Basic paging re-runs the query for each page. If records are added or
  removed during a traversal, a record can move across a page boundary and be
  repeated or missed in that pass; the next snapshot sees it. Stable paging
  (`stablepaging=1`) expires pages and cannot resume after a restart, so it is
  not used.
- Assets only. Work orders (`MXAPIWODETAIL`) are named in the guide, but no
  response example of that collection is given, so no fields could be cited.
- No asset meters, child objects, related-object (`location.status`) or
  `rel.` selections.
- Absolute record links contain the server's public host: changing the public
  URI changes every identity (shown as a reformatted id, never merged).
- Only API keys; no SAML, LDAP or session login.

## Run it

See the tutorial: `docs/tutorials/adapter-native-maximo.md`.

```
--simulate 127.0.0.1:PORT record.json [env:APIKEY]
--collect installed-artifact endpoint settings.json outbox.db env:INGRESS_TOKEN [env:APIKEY]
--package-manifest artifact hash bytes
```
