# Autodesk documents (Construction Cloud, BIM 360 Docs, Fusion Team), read-only

**Not proven on a real system.** This profile and its simulator were built only
from Autodesk's published Data Management API specification. No request has
been sent to Autodesk's servers. The API is a cloud service with no container
image, so there is no real-server smoke case.

This folder is a **profile**: data only, over the generic package
`native-http-json` (see `connectors/native-http-json/README.md`). There is no
Autodesk crate; the request, paging, field table and citations are files here.

What it reads: the latest version of every document in one folder and its
subfolders, with its version number, as a snapshot. The Data Management API is
the one document store behind Autodesk Construction Cloud and BIM 360 Docs
projects (the current specification calls them "Forma" projects) and Fusion
Team hubs, so one profile serves them all; the endpoint names the folder.

## Engineering knowledge, not business records

A document version is a **proposal for context**: it says "this drawing
exists, at this version, in this folder", with its source (scope, instance =
the folder you name) and revision (`/version_number`, plus the record's byte
hash). Kyubi's business contract only keeps and shows records; nothing is added
to Kyubi's model from them. Which asset a drawing documents is a person's
decision. The business contract has no record type that is a proposal to link
a record to an asset, and no screen to accept one; that gap is the main
lane's. This API has no part structures; see
`connectors/native-autodesk-vault` for Vault's parts and bills of materials.

## Where the documentation came from

All citations (`citations.json`) are Autodesk's OpenAPI specifications in the
Apache-2.0 repository
<https://github.com/autodesk-platform-services/aps-sdk-openapi> (commit
`1e2490246`, 2026-11-05; Autodesk generates its APS SDKs from them):
`datamanagement/datamanagement.yaml` (Data Management, `info.version` 1.0) and
`authentication/authentication.yaml` (OAuth 2.0). Read as documentation only.
aps.autodesk.com could not be reached from the build sandbox, so nothing here
comes from it.

## The one request it sends

```
GET {endpoint}search
Authorization: Bearer {value of the referenced token}      (real settings)
```

`{endpoint}` is the folder's address:
`https://developer.api.autodesk.com/data/v1/projects/{project_id}/folders/{folder_id}/`.
`project_id` is the project id with the `b.` prefix the specification asks
for; `folder_id` is the folder's URN (for example
`urn:adsk.wipprod:fs.folder:co.0J4paz_FQgWPX2QRsaBkiw`). The folder is part of
the endpoint, not of the profile's path, because a URN holds `:` and the shared
read transport refuses `:` inside a planned path segment.

| Part | What the specification says |
|---|---|
| `folders/{folder_id}/search` | "Searches the specified folder and its subfolders and returns a list of the latest versions of the items you can access." Works with BIM 360 and Forma projects. Scopes `data:read` and `data:search`. |
| `data` | the records: version objects (`VersionData`) |
| `links.next.href` | the next page; "available only if the response is split across multiple pages". Example links are paths from the server root with the URN percent-encoded; the reader decodes them, accepts them only for this folder's `search` on the endpoint's origin, and stops when there is none. |
| `included`, `meta.approximateNumberOfPages` | the items behind the versions and an approximate page count; not read |
| `filter[...]`, `page[number]` | documented; no filter is sent; the page number arrives inside the next link |

## Field mapping

Mapping: [`mapping.json`](mapping.json); wording and line numbers in
[`citations.json`](citations.json).

| Field | Neutral name | Required | Check | Documented |
|---|---|---|---|---|
| `type` | `/type` | yes | `versions` | resource type, only `versions` |
| `id` | `/id` | yes | as in every example: `urn:adsk.<env>:fs.file:vf.<id>?version=<n>` | "URN of the version object"; the identity, exact |
| `attributes.name` | `/name` | yes | none | the file name (`displayName` is reserved for BIM 360) |
| `attributes.versionNumber` | `/version_number` | yes | JSON integer | "Version number of this versioned file" |
| `attributes.mimeType` | `/mime_type` | no | none | MIME type of the content |
| `attributes.fileType` | `/file_type` | no | none | file type, only for files |
| `attributes.storageSize` | `/size_bytes` | no | JSON integer | size in bytes, only for files |
| `attributes.createTime`, `lastModifiedTime` | `/created`, `/last_modified` | yes | RFC 3339 date-time | when created / last modified |
| `attributes.createUserName`, `lastModifiedUserName` | `/created_by`, `/last_modified_by` | yes | none | user names |
| `relationships.item.data.type`, `.id` | `/document/type`, `/document/id` | no | `items` | the item (document lineage) this is a version of |

Left unmapped on purpose (kept raw, shown `Unmapped`): `displayName`, user
ids, the type-specific `extension` object, every hypertext link and storage
pointer. Anything else a server adds is kept raw; never guessed.

Shared suite: 12 cases. Skipped with reasons: no number is documented as text
(`versionNumber` and `storageSize` are JSON numbers) and no unit is documented.

## Credentials

`real-settings.json` sends `Authorization: Bearer` with the token named by
reference (`env:APS_ACCESS_TOKEN`). Kyubi does not get the token: Autodesk's
token request is a POST with client credentials, and this reader sends GET
only. Get a two- or three-legged token with the `data:read` and `data:search`
scopes outside Kyubi; every token example in the specification lasts
`expires_in: 3599` seconds, so it must be renewed outside Kyubi too.

A refused token (401), a refused permission (403) or an unknown project or
folder (404) stops collection with the profile's explanation; nothing is
retried and nothing is marked sent.

## Versions

Speaks the Data Management API paths `/data/v1` (specification 1.0). No end of
this version is announced in the cited specification; aps.autodesk.com could
not be read here, so an announcement there is not excluded.

## Limits and what is not implemented

- Latest versions only (what `search` returns); older versions of a document
  are not read. Snapshots only; no change history; deletions are not seen.
- One folder tree per settings file; a site reads several folders with several
  endpoints and instances.
- No token step; no writes of any kind (folders, items, versions, uploads and
  commands exist in the specification and are never sent); no downloads.
- No part structures (not in this API) and no Fusion part data (the
  Manufacturing Data Model API is GraphQL over POST).

## Run it

See the tutorial: `docs/tutorials/adapter-native-autodesk-docs.md`.

```
native-http-json --simulate 127.0.0.1:PORT connectors/native-autodesk-docs record.json
native-http-json --collect installed-artifact https://developer.api.autodesk.com/data/v1/projects/b.PROJECT/folders/FOLDER-URN/ connectors/native-autodesk-docs/real-settings.json connectors/native-autodesk-docs/mapping.json outbox.db env:INGRESS_TOKEN
```
