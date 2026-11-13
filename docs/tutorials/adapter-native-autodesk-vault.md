# Read drawings, parts and part lists from Autodesk Vault, without changing it

Think of a visitor in the engineering archive who may read the drawing
register, the parts register and each assembly's parts list and copy them
down, but may not check anything in or out, and does not decide which machine
in the plant a drawing or part belongs to. Kyubi reads Vault's file versions
(drawings and models with their revision), item versions (parts), one item's
bill of materials (which part belongs to which) and the files attached to that
item (which drawing documents it). Each arrives as a proposal for context,
showing where it came from and its revision. Nothing is added to Kyubi's model
from it; that stays a person's decision. It never writes to Vault.

This is a **profile**, not a program of its own: `connectors/native-autodesk-vault`
holds the requests, paging, field tables and citations as data, read by the
generic `native-http-json` package.

**Not proven on a real system.** It was built from Autodesk's published Vault
Data API specification (2.0.17) and tried only against the stand-in the generic
package serves from this profile. Every request and field, with the line of the
specification it comes from, is in `connectors/native-autodesk-vault/README.md`
and `citations.json`.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
There is one case per part: `native-autodesk-vault-file-versions`,
`native-autodesk-vault-item-versions`, `native-autodesk-vault-bom` and
`native-autodesk-vault-item-files`.

Windows PowerShell:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-autodesk-vault-bom
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-autodesk-vault-bom
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-autodesk-vault-bom
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-autodesk-vault-bom
```

The rehearsal first runs the shared business checks over every profile (this
folder's lines include `native-autodesk-vault/settings-bom.json: 9 shared cases
passed; not expressible: [...]`, then `All profile parts: 178 shared cases
passed`), starts the stand-in, installs the generic package, collects the
first row of assembly `201`'s parts list (`9001`: one of part `202`), restarts
and collects it again without adding a copy. Then it edits the row:

1. `quantity` becomes `qty`. Expect
   `Proposal /quantity: Missing; raw field retained; mapping unchanged` and
   `Proposal /qty: Unmapped; raw field retained; mapping unchanged`.
2. `instCount` is added. Expect
   `Proposal /instCount: Unmapped; raw field retained; mapping unchanged`.
3. After each: `Durably acknowledged: 1 in 1 pages; snapshot only, not complete change history`.
   It ends with `PASS native-autodesk-vault-bom/short` and `PASS native-autodesk-vault-bom/deep`.

The other three cases do the same with `revision` / `revisionLabel` (file
versions), `title` / `displayTitle` (item versions) and `itemAssociationType`
/ `associationType` (item files).

To see a request without sending it:

```sh
./target/debug/native-http-json --plan connectors/native-autodesk-vault/settings-file-versions.json
```

```text
{"body":null,"login":null,"method":"GET","path":["vaults","1","file-versions"],"query":[{"name":"option[latestOnly]","value":"true"},{"name":"limit","value":"100"}]}
```

```sh
./target/debug/native-http-json --plan connectors/native-autodesk-vault/settings-bom.json
```

```text
{"body":null,"login":null,"method":"GET","path":["vaults","1","item-versions","201","bill-of-materials"],"query":[]}
```

`1` is the Knowledge Vault (`vault`) and `201` the item version
(`item_version`) in the settings' `vars`; change them for your site.

To look at the stand-in yourself, requiring a token named by reference (the
token is never typed on its command line):

```sh
demo=$(mktemp -d) && cp connectors/native-autodesk-vault/record-file-versions.json "$demo/record.json"
VAULT_DEMO_TOKEN='Bearer V:demo' ./target/debug/native-http-json --simulate 127.0.0.1:18949 connectors/native-autodesk-vault "$demo/record.json" --require Authorization env:VAULT_DEMO_TOKEN
```

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-autodesk-vault/record-file-versions.json $record
$env:VAULT_DEMO_TOKEN = 'Bearer V:demo'
.\target\debug\native-http-json.exe --simulate 127.0.0.1:18949 connectors/native-autodesk-vault $record --require Authorization env:VAULT_DEMO_TOKEN
```

It prints `READY http://127.0.0.1:18949/AutodeskDM/Services/api/vault/v2/`. In a
second window:

```sh
curl -s -H 'Authorization: Bearer V:demo' 'http://127.0.0.1:18949/AutodeskDM/Services/api/vault/v2/vaults/1/file-versions?option%5BlatestOnly%5D=true&limit=100'
```

```powershell
Invoke-RestMethod -Headers @{Authorization='Bearer V:demo'} 'http://127.0.0.1:18949/AutodeskDM/Services/api/vault/v2/vaults/1/file-versions?option%5BlatestOnly%5D=true&limit=100' | ConvertTo-Json -Depth 5
```

```text
{"results":[{"id":"101","name":"P-101 pump housing.idw","version":3,"revision":"B","state":"Released","category":"Engineering","classification":"DesignDocument","createDate":"2026-05-04T09:12:00Z","lastModifiedDate":"2026-05-04T09:10:41Z","createUserName":"designer","parentFolderId":"7","isCheckedOut":false,"file":{"id":"55","url":"/AutodeskDM/Services/api/vault/v2/vaults/1/files/55"}}]}
```

Without the header it answers `401`. Put several versions in the file as a
JSON array: the stand-in answers two per page with `pagination.nextUrl`, a
path from the server root, which Kyubi follows until it is absent. Add
`--settings settings-bom.json` (with `record-bom.json`) to serve the parts list
instead. Stop with Ctrl+C; this inspection stores nothing.

For a real Vault, collect with `connectors/native-autodesk-vault/real-settings.json`
and the endpoint `http(s)://<your Vault server or Gateway>/AutodeskDM/Services/api/vault/v2/`.
It sends `Authorization: Bearer` from `env:VAULT_ACCESS_TOKEN`: a Vault session
token (`V:...`) or, where Autodesk Account mapping is on, an Autodesk ID
three-legged token, obtained outside Kyubi (Vault's own sign-in is a POST with
the password, which Kyubi does not send). Add the same header to the other
settings files.

## What goes wrong

- Missing, expired or wrong token: `401`. Collection stops with
  `HTTP 401: Vault refused the token ... renew it and check the env: reference`;
  nothing is retried or marked sent. `403` (no permission) and `404` (wrong
  `vault` or `item_version`) are shown the same way.
- Any write is refused: `POST`, `PATCH`, `PUT` or `DELETE` gets `405`. Kyubi
  never checks in, checks out or changes a state.
- A next URL to another host or another list is refused instead of followed.
- A real Vault sends more fields (colours, permission flags, site properties).
  They are kept and listed as `Unmapped`; this is expected.
- A drawing or a parts list is never linked to a plant asset by Kyubi. The
  records only show what Vault says; linking is your decision.
- Snapshots only: latest versions, no history; deletions are not seen.
