# Read IBM Maximo assets without changing Maximo

Think of a visitor with a library card who may read any shelf but may not take,
lend or reshelve a book. Kyubi reads Maximo's asset list page by page, keeps each
record exactly as Maximo sent it, and gives the fields it understands neutral
names. Fields it does not understand stay in the record and are listed for you
to review. It never writes to Maximo.

Maximo is a **profile**, not a program of its own: the folder
`connectors/native-maximo` holds the request, paging, field table and
citations as data, and the generic `native-http-json` package reads them.

**Not proven on a real system.** This was built from IBM's public Maximo REST
API Guide and tried only against the stand-in the generic package serves from
this profile. Every request and field, with the page it comes from, is in
`connectors/native-maximo/README.md` and `citations.json`.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.

Windows PowerShell (name your interpreter explicitly; a bare `python` can pick
an old one):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-maximo
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-maximo
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-maximo
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-maximo
```

The rehearsal runs the shared business suite over every profile folder
(one child run per profile part; Maximo's line is
`native-maximo/settings.json: 14 shared cases passed; not expressible: []`, and
the summary `All profile parts: 166 shared cases passed`),
starts the Maximo stand-in, installs the generic package, collects the asset
`A6002`, restarts and collects it again without adding a copy. Then, while the
stand-in keeps running, it edits the asset:

1. `description` becomes `new_description`. Expect
   `Proposal /description: Missing; raw field retained; mapping unchanged` and
   `Proposal /new_description: Unmapped; raw field retained; mapping unchanged`.
2. `field_from_source` is added. Expect
   `Proposal /field_from_source: Unmapped; raw field retained; mapping unchanged`.
3. After each change: `Durably acknowledged: 1 in 1 pages; snapshot only, not complete change history`.
   It ends with `PASS native-maximo/short` and `PASS native-maximo/deep`.

"1 in 1 pages": the answer has no `responseInfo.nextPage`, so no further page
is asked for.

To see the request without sending it:

```sh
./target/debug/native-http-json --plan connectors/native-maximo/settings.json 2
```

```text
{"body":null,"login":null,"method":"GET","path":["oslc","os","mxapiasset"],"query":[{"name":"lean","value":"1"},{"name":"oslc.select","value":"assetnum,siteid,description,location,status,changedate"},{"name":"oslc.orderBy","value":"+siteid,+assetnum"},{"name":"pageno","value":"2"},{"name":"oslc.pageSize","value":"20"}]}
```

Without the `2` it is the first page, which carries no `pageno`.

To look at the stand-in yourself, copy its record and start it requiring an
API key named by reference (the key itself is never typed on its command line):

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-maximo/record.json $record
$env:MAXIMO_DEMO_APIKEY = 'demo-key'
.\target\debug\native-http-json.exe --simulate 127.0.0.1:18946 connectors/native-maximo $record --require apikey env:MAXIMO_DEMO_APIKEY
```

```sh
demo=$(mktemp -d) && cp connectors/native-maximo/record.json "$demo/record.json"
MAXIMO_DEMO_APIKEY=demo-key ./target/debug/native-http-json --simulate 127.0.0.1:18946 connectors/native-maximo "$demo/record.json" --require apikey env:MAXIMO_DEMO_APIKEY
```

It prints `READY http://127.0.0.1:18946/maximo/`. In a second window:

```powershell
Invoke-RestMethod -Headers @{apikey='demo-key'} 'http://127.0.0.1:18946/maximo/oslc/os/mxapiasset?lean=1&oslc.select=assetnum,siteid,description,location,status,changedate&oslc.orderBy=%2Bsiteid,%2Bassetnum&oslc.pageSize=20'
```

```sh
curl -s -H 'apikey: demo-key' 'http://127.0.0.1:18946/maximo/oslc/os/mxapiasset?lean=1&oslc.select=assetnum,siteid,description,location,status,changedate&oslc.orderBy=%2Bsiteid,%2Bassetnum&oslc.pageSize=20'
```

```text
{"member":[{"href":"http://localhost/maximo/oslc/os/mxapiasset/_QTYwMDIvRkxFRVQ-","_rowstamp":"36654","assetnum":"A6002","siteid":"FLEET","description":"Highway Tractor, Class 8 Truck, Cummins M11 , Spic","location":"DALTERM","status":"NOT READY","status_description":"Not Ready","changedate":"2005-01-30T12:34:01-05:00"}],"responseInfo":{"pagenum":1}}
```

The stand-in answers only the request the profile sends: leave out
`oslc.select` and it answers `400`. Put several assets in the file as a JSON
array and lower `oslc.pageSize`: `responseInfo` then carries `nextPage`, which
is how Kyubi knows to ask for `pageno=2`. Stop with Ctrl+C. This inspection
stores nothing.

For a real server, collect with `connectors/native-maximo/real-settings.json`:
it adds the `apikey` header from `env:MAXIMO_APIKEY`. Use the `/api` route
(`"list_path":["api","os","mxapiasset"]`) if your application server protects
`/oslc`.

## What goes wrong

- Missing or wrong API key: the stand-in answers `401` (try the request without
  the header). Collection stops with `HTTP 401: Maximo refused the request: the
  API key is missing, wrong, revoked or expired ... Check the apikey header
  reference`, and nothing is marked sent. Check the `env:` reference names a
  variable that holds a valid, unexpired key; on a real server the key acts as
  its Maximo user and only sees what that user may see.
- Any write is refused: `POST`, `PATCH`, `PUT` or `DELETE` gets `405`. Kyubi
  never sends one.
- An answer whose `responseInfo.pagenum` is not the page asked for, or a page
  larger than `oslc.pageSize`, is refused instead of looping or skipping.
- A real Maximo also sends `..._collectionref` links on each asset. They are
  kept and listed as `Unmapped` proposals; this is expected.
- If the server's public address changes, record links change, so the same
  asset shows as a new id beside the old one. Neither is merged or chosen.
- These are snapshots, not complete change history. A record that moves
  between pages while Kyubi is paging may repeat or be missed in that pass;
  the next snapshot sees it.
