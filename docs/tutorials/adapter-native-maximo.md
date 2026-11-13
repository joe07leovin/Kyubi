# Read IBM Maximo assets without changing Maximo

Think of a visitor with a library card who may read any shelf but may not take,
lend or reshelve a book. Kyubi reads Maximo's asset list page by page, keeps each
record exactly as Maximo sent it, and gives the fields it understands neutral
names. Fields it does not understand stay in the record and are listed for you
to review. It never writes to Maximo.

**Not proven on a real system.** This was built from IBM's public Maximo REST
API Guide and tried only against the small Maximo stand-in that ships with it.
Every request and field, with the page it comes from, is listed in
`connectors/native-maximo/README.md`.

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

The rehearsal starts the Maximo stand-in, installs the package, runs the 14
mismatch checks (`test result: ok. 14 passed`), collects the asset `A6002`,
restarts and collects it again without adding a copy. Then, while the stand-in
keeps running, it edits the asset:

1. `description` becomes `new_description`. Expect
   `Proposal /description: Missing; raw field retained; mapping unchanged` and
   `Proposal /new_description: Unmapped; raw field retained; mapping unchanged`.
2. `field_from_source` is added. Expect
   `Proposal /field_from_source: Unmapped; raw field retained; mapping unchanged`.
3. After each change: `Durably acknowledged: 1; snapshot only, not complete change history`.
   It ends with `PASS native-maximo/short` and `PASS native-maximo/deep`.

To look at the stand-in yourself, copy its record and start it with an API key
named by reference (the key itself is never typed on the command line):

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-maximo/record.json $record
$env:MAXIMO_DEMO_APIKEY = 'demo-key'
.\target\debug\native-maximo.exe --simulate 127.0.0.1:18946 $record env:MAXIMO_DEMO_APIKEY
```

```sh
demo=$(mktemp -d) && cp connectors/native-maximo/record.json "$demo/record.json"
MAXIMO_DEMO_APIKEY=demo-key ./target/debug/native-maximo --simulate 127.0.0.1:18946 "$demo/record.json" env:MAXIMO_DEMO_APIKEY
```

It prints `READY http://127.0.0.1:18946/maximo/`. In a second window:

```powershell
Invoke-RestMethod -Headers @{apikey='demo-key'} 'http://127.0.0.1:18946/maximo/oslc/os/mxapiasset?lean=1&oslc.pageSize=10'
```

```sh
curl -s -H 'apikey: demo-key' 'http://127.0.0.1:18946/maximo/oslc/os/mxapiasset?lean=1&oslc.pageSize=10'
```

You see `member` with one asset (`assetnum` `A6002`, `siteid` `FLEET`,
`status` `NOT READY`, `changedate` `2005-01-30T12:34:01-05:00`) and
`responseInfo` with `pagenum` 1. Put several assets in the file as a JSON
array and lower `oslc.pageSize`: `responseInfo` then carries a `nextPage` link
with `pageno=2`, which is how Kyubi walks the pages. Stop with Ctrl+C. This
inspection does not store anything.

## What goes wrong

- Missing or wrong API key: the stand-in answers `401` (try the request without
  the header). Collection stops with
  `business source page could not be acquired or decoded`, and nothing is
  marked sent. Check the `env:` reference names a variable that holds a valid,
  unexpired key; on a real server the key acts as its Maximo user and only sees
  what that user may see.
- Any write is refused: `POST`, `PATCH`, `PUT` or `DELETE` gets `405`. Kyubi
  never sends one.
- A next-page link that does not follow the current page (`pageno` not equal
  to `pagenum + 1`) refuses the page instead of looping or skipping.
- A real Maximo also sends `..._collectionref` links on each asset. They are
  kept and listed as `Unmapped` proposals; this is expected.
- If the server's public address changes, record links change, so the same
  asset shows as a new id beside the old one. Neither is merged or chosen.
- These are snapshots, not complete change history. A record that moves
  between pages while Kyubi is paging may repeat or be missed in that pass;
  the next snapshot sees it.
