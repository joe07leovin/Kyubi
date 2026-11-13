# Read which drawings exist in an Autodesk folder, without changing it

Think of a visitor at a drawing office who may look through the plan chest and
write down each drawing's title and revision, but may not take, mark or file
anything, and does not decide which machine a drawing belongs to. Kyubi reads
the latest version of every document in one folder of Autodesk Construction
Cloud, BIM 360 Docs or Fusion Team, keeps each record exactly as sent, and
shows it as a proposal: "this document exists, at this version". Which asset
it documents stays your decision. It never writes to Autodesk.

This is a **profile**, not a program of its own: `connectors/native-autodesk-docs`
holds the request, paging, field table and citations as data, read by the
generic `native-http-json` package.

**Not proven on a real system.** It was built from Autodesk's published
Data Management API specification and tried only against the stand-in the
generic package serves from this profile. Every request and field, with the
page it comes from, is in `connectors/native-autodesk-docs/README.md` and
`citations.json`.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.

Windows PowerShell:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-autodesk-docs
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-autodesk-docs
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-autodesk-docs
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-autodesk-docs
```

The rehearsal first runs the shared business checks over every profile (this
one's line is `native-autodesk-docs/settings.json: 12 shared cases passed;
not expressible: [...]`, then `All profile parts: 178 shared cases passed`),
starts the stand-in, installs the generic package, collects the drawing
`P-101 general arrangement.pdf` (version 3), restarts and collects it again
without adding a copy. Then it edits the record while the stand-in runs:

1. `type` becomes `kind`. Expect
   `Proposal /type: Missing; raw field retained; mapping unchanged` and
   `Proposal /kind: Unmapped; raw field retained; mapping unchanged`.
2. `field_from_source` is added. Expect
   `Proposal /field_from_source: Unmapped; raw field retained; mapping unchanged`.
3. After each: `Durably acknowledged: 1 in 1 pages; snapshot only, not complete change history`.
   It ends with `PASS native-autodesk-docs/short` and `PASS native-autodesk-docs/deep`.

To see the request without sending it:

```sh
./target/debug/native-http-json --plan connectors/native-autodesk-docs/settings.json
```

```text
{"body":null,"login":null,"method":"GET","path":["search"],"query":[]}
```

Only `search` is planned: the folder itself is the endpoint, because a folder
id is a URN with `:` in it, which may not go inside a planned path segment.

To look at the stand-in yourself:

```sh
demo=$(mktemp -d) && cp connectors/native-autodesk-docs/record.json "$demo/record.json"
./target/debug/native-http-json --simulate 127.0.0.1:18948 connectors/native-autodesk-docs "$demo/record.json"
```

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
Copy-Item connectors/native-autodesk-docs/record.json (Join-Path $demo.FullName 'record.json')
.\target\debug\native-http-json.exe --simulate 127.0.0.1:18948 connectors/native-autodesk-docs (Join-Path $demo.FullName 'record.json')
```

It prints
`READY http://127.0.0.1:18948/data/v1/projects/b.demo-project/folders/urn:adsk.wipprod:fs.folder:co.demo-folder/`.
In a second window:

```sh
curl -s 'http://127.0.0.1:18948/data/v1/projects/b.demo-project/folders/urn:adsk.wipprod:fs.folder:co.demo-folder/search'
```

```powershell
Invoke-RestMethod 'http://127.0.0.1:18948/data/v1/projects/b.demo-project/folders/urn:adsk.wipprod:fs.folder:co.demo-folder/search' | ConvertTo-Json -Depth 8
```

```text
{"data":[{"type":"versions","id":"urn:adsk.wipprod:fs.file:vf.4cW918j8QsynzG0oZ6_Nbg?version=3","attributes":{"name":"P-101 general arrangement.pdf","versionNumber":3,"mimeType":"application/pdf","fileType":"pdf","storageSize":482113,"createTime":"2026-05-04T09:12:00+00:00","createUserName":"Designer","lastModifiedTime":"2026-05-04T09:12:41+00:00","lastModifiedUserName":"Designer"},"relationships":{"item":{"data":{"type":"items","id":"urn:adsk.wipprod:dm.lineage:4cW918j8QsynzG0oZ6_Nbg"}}}}]}
```

Put several versions in the file as a JSON array: the stand-in answers two per
page with `links.next.href`, which Kyubi follows to the end. Stop with Ctrl+C;
this inspection stores nothing.

For a real folder, collect with `connectors/native-autodesk-docs/real-settings.json`
and the folder's address as the endpoint,
`https://developer.api.autodesk.com/data/v1/projects/b.<project id>/folders/<folder URN>/`.
It sends `Authorization: Bearer` from `env:APS_ACCESS_TOKEN`: a token with the
`data:read` and `data:search` scopes that you get from Autodesk outside Kyubi.
It lasts about an hour; renew it there.

## What goes wrong

- Missing, expired or wrong token: Autodesk answers `401`. Collection stops with
  `HTTP 401: Autodesk refused the token ... renew it and check the env: reference`;
  nothing is marked sent. `403` (no permission) and `404` (wrong project or
  folder in the endpoint) are shown the same way.
- Any write is refused: `POST`, `PATCH`, `PUT` or `DELETE` gets `405`. Kyubi
  never sends one.
- A next link to another host or another folder is refused instead of followed.
- A real answer carries more than the stand-in: links, user ids and an
  `extension` object on each version. They are kept and listed as `Unmapped`;
  this is expected.
- A version id spelled differently (for example percent-encoded) shows as a new
  id beside the old one, with a format proposal; neither is merged.
- Snapshots only: the latest version of each document, no history. Older
  versions and deleted documents are not seen.
