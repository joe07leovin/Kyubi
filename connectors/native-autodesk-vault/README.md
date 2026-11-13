# Autodesk Vault: documents, parts and part structures, read-only

**Not proven on a real system.** This profile and its simulator were built only
from Autodesk's published Vault Data API specification. No request has been
sent to a real Vault server or Vault Gateway. There is no Vault container
image, so there is no real-server smoke case.

This folder is a **profile**: data only, over the generic package
`native-http-json` (see `connectors/native-http-json/README.md`). There is no
Vault crate; requests, paging, field tables and citations are files here.

## Engineering knowledge, not business records

Vault holds what engineering knows: drawings and models with their revision,
parts (items) and which part belongs to which. Kyubi reads these as
**proposals for context**, never as facts about the plant:

- Each record arrives through the business envelope with its source (scope,
  instance = the Vault you name, an entity kind) and its exact bytes; the
  revision label and version number are mapped fields (`/revision`,
  `/version`), and the record's own revision is the hash of its bytes.
- Nothing is added to Kyubi's model from these records. Kyubi's business
  contract only keeps and shows records; it creates no asset, document link
  or part list. Saying "this drawing documents pump P-101" or "P-101 has these
  parts" stays a person's decision, made from what is shown here.
- The entity kinds say what each record proposes:
  `engineering_document_version`, `engineering_part_version`,
  `engineering_bom_link_{item_version}` (one parent-child row of that item's
  structure) and `engineering_item_file_{item_version}` (a file that documents
  that item, with how: `Primary`, `Secondary`, ...).

Known gap: the business contract has no record type that *is* a proposal to
link a record to a plant asset, and no screen where a person accepts one.
Today the proposal is the record itself, kept and shown; acting on it waits
for the main lane.

## Where the documentation came from

All citations (`citations.json`) are from Autodesk's Vault Data API
specification, OpenAPI 3.0.1, `info.version` 2.0.17, published in
<https://github.com/autodesk-platform-services/vault-data-api-samples>
(commit `d9f5d653`, 2026-10-14), file
`vault-data-api-web-demo/public/Vault REST Public API.yml`, plus that
repository's READMEs and Autodesk's own Power BI connector sample in it. The
repository states no licence; it was read as documentation only and no code
was copied. The developer's guide on aps.autodesk.com could not be reached from
the build sandbox, so nothing here comes from it.

## The requests it sends

Every request is a GET below the endpoint, which is the Vault server (or
Vault Gateway) address followed by `/AutodeskDM/Services/api/vault/v2/`
(`endpoint_suffix` checks it). Setup variables: `vault` (the Knowledge Vault
id) and, for the last two parts, `item_version` (an item version id).

| Part (settings file) | Request | Records | Paging |
|---|---|---|---|
| file versions (`settings-file-versions.json`) | `vaults/{vault}/file-versions?option[latestOnly]=true&limit=100` | `results` | `pagination.nextUrl` |
| item versions (`settings-item-versions.json`) | `vaults/{vault}/item-versions?option[latestOnly]=true&limit=100` | `results` | `pagination.nextUrl` |
| bill of materials (`settings-bom.json`) | `vaults/{vault}/item-versions/{item_version}/bill-of-materials` | `itemBomLinks` | none documented: one answer |
| item files (`settings-item-files.json`) | `vaults/{vault}/item-versions/{item_version}/associated-files` | `results` | `pagination.nextUrl` |

Paging, as the specification states it: `nextUrl` is "the URL used to retrieve
the next page of results ... When null or absent, this is the final page. Note
that a page may be empty but still include a next page URL." Its examples are
paths from the server root (`/AutodeskDM/Services/api/vault/v2/...?limit=2&cursorState=...`).
The reader follows such a link only on the endpoint's own origin and only for
the same list resource, and stops when it is absent. The file versions
schema's description says "without pagination", while the shared `limit` and
`cursorState` parameters and Autodesk's Power BI sample page that same
request; following `nextUrl` when present is safe either way.

The bill of materials uses its defaults: `Latest` BOM, all levels, a tree view
(`option[bomType]`, `option[oneLevel]` are documented and can be added as
`query` entries).

## Field mapping

Mappings are data (`mapping-*.json`); each rule's wording and line numbers are
in `citations.json`. Neutral names follow the documented meaning; nothing is
renamed into a meaning the specification does not give.

File versions (`FileVersion`): `id` (iteration id, identity), `name`,
`version` (number), `revision` (revision label), `state`, `category`,
`classification` (one of nine documented values), `createDate` and
`lastModifiedDate` (date-time), `createUserName`, `parentFolderId`,
`isCheckedOut`, `file.id` (master id) and `file.url`.

Item versions (`ItemVersion`): `id` (identity), `number`, `version`,
`revision`, `title`, `state`, `category`, `isLatestObsolete`, `item.id`
(master id), `item.url`.

BOM links (`ItemBomLink`): `id` (identity), `parentItemId`, `childItemId`
(the specification does not say whether these are master or iteration ids;
kept as sent), `quantity` and `units` (text; no number or unit format is
documented, so neither is read as a number), `bomOrder`, `positionNumber`,
`included`, `cad`, `bomLinkMasterId`.

Item files (`ItemAssociatedFileVersion`): `itemAssociationType` (one of eight
documented values) and the file's `id` (identity), `name`, `version`,
`revision`, `classification`, `createDate`.

### Left unmapped on purpose

Display colours, permission and visibility flags, check-out details, sizes
that are "only valid if isCheckedOut is false", site property values
(`properties`, `option[propDefIds]`), extended models, and BOM rows' component,
grouping and reference-designator fields. They are kept raw and shown as
`Unmapped` if a server sends them. The BOM answer's `itemVersions`,
`occurrences` and `bOMComponents` arrays are outside the records pointer and
not read (the item versions part reads item versions). Anything else is kept
raw and shown as unmapped; never guessed.

### Shared suite

The unchanged shared business suite runs once per part (`suite` in
`profile.json`): file versions and item files 10 cases each, item versions
and BOM 9 each. Skipped cases are named with reasons: the specification
lists no required fields (only the identity, without which there is no
record), documents no id format (so a reformatted id cannot be told from
another id), no number written as text and no unit format; item versions and
BOM links carry no date.

## Credentials

Every request carries `Authorization: Bearer {token}` with the token named by
reference in `real-settings.json` (`env:VAULT_ACCESS_TOKEN`). The specification
accepts a Vault session token (`V:...`, from Vault or Windows sign-in) or, when
Autodesk Account mapping is on, an Autodesk ID three-legged token. Kyubi does
not sign in: Vault's sign-in is `POST /sessions` with the password in a JSON
body, and this reader sends GET only. The token is obtained outside Kyubi,
expires, and must be renewed there. The other parts take the same header: add
`{"name":"Authorization","reference":"env:VAULT_ACCESS_TOKEN","prefix":"Bearer"}`
to their `headers`.

A refused token gets the documented 401; collection stops with the profile's
explanation, nothing is retried and nothing is marked sent. 403 (permission)
and 404 (unknown vault or item version) are shown the same way.

## Versions

Speaks the Vault Data API v2 (`/AutodeskDM/Services/api/vault/v2`, specification
2.0.17). No end of this version is announced in the cited specification; the
developer's guide could not be read here, so an announcement there is not
excluded. A later shape is a new settings file beside these.

## Limits and what is not implemented

- Snapshots only; no change history; deletions are not seen.
- No sign-in step (see Credentials); no Windows sign-in.
- One item version per BOM and item-files settings (`item_version`); a site
  reads several by keeping several settings files.
- No writes of any kind: check-in, check-out, property, state and lifecycle
  updates, uploads and jobs exist in the specification and are never sent.
- No file content, thumbnails or visualisation downloads.

## Run it

See the tutorial: `docs/tutorials/adapter-native-autodesk-vault.md`.

```
native-http-json --simulate 127.0.0.1:PORT connectors/native-autodesk-vault record.json [--settings settings-bom.json]
native-http-json --collect installed-artifact https://vault.example/AutodeskDM/Services/api/vault/v2/ connectors/native-autodesk-vault/real-settings.json connectors/native-autodesk-vault/mapping-file-versions.json outbox.db env:INGRESS_TOKEN
```
