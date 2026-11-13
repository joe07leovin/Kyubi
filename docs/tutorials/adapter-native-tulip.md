# Read Tulip Tables without changing Tulip

Think of photocopying a clipboard on the shop floor: you take a copy of every
sheet as it is, and the clipboard stays where it was, untouched. Kyubi reads a
Tulip Table, keeps each record exactly as Tulip sent it, and gives the few
fields Tulip documents neutral names. The table's own columns (each plant
defines its own) stay in the record and are listed for you to review. Kyubi
never writes to Tulip.

Tulip is a **profile**, not a program of its own: the folder
`connectors/native-tulip` holds the requests, paging, field tables and
citations as data, and the generic `native-http-json` package reads them.

**Not proven on a real system.** This was built from material Tulip publishes
(its Power Platform connector and its MCP server) and tried only against the
stand-in the generic package serves from this profile. Every request and field, with its
source, is in `connectors/native-tulip/README.md` and `citations.json`.
App completion records are **not** read: no documented endpoint for them could
be found.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.

Windows PowerShell (name your interpreter explicitly; a bare `python` can pick
an old one):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-tulip
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-tulip
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-tulip
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-tulip
```

The rehearsal runs the shared business suite over every profile folder
(one child run per profile part; Tulip's line is
`native-tulip/settings.json: 14 shared cases passed; not expressible: []`, and
the summary `All profile parts: 166 shared cases passed`),
starts the Tulip stand-in, installs the generic package, collects the record `WO-1001`,
restarts and collects it again without adding a copy. Then, while the stand-in
keeps running, it edits the record:

1. `_updatedAt` becomes `updatedAt`. Expect
   `Proposal /_updatedAt: Missing; raw field retained; mapping unchanged` and
   `Proposal /updatedAt: Unmapped; raw field retained; mapping unchanged`.
2. A column `station` is added. Expect
   `Proposal /station: Unmapped; raw field retained; mapping unchanged`.
3. After each change: `Durably acknowledged: 1 in 2 pages; snapshot only, not complete change history`.
   It ends with `PASS native-tulip/short` and `PASS native-tulip/deep`.

"1 in 2 pages": Tulip's answer is a bare array with no position or total, so
Kyubi asks `offset=0&limit=100`, then `offset=1&limit=100`, and the empty
answer ends the walk. A table of 250 records is read in four requests.

To look at the stand-in yourself, copy its record and start it requiring an
API key and secret named by reference (neither is typed on its command line):

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-tulip/record.json $record
$env:TULIP_DEMO_KEY = 'demo-key'; $env:TULIP_DEMO_SECRET = 'demo-secret'
.\target\debug\native-http-json.exe --simulate 127.0.0.1:18947 connectors/native-tulip $record --require-basic env:TULIP_DEMO_KEY env:TULIP_DEMO_SECRET
```

```sh
demo=$(mktemp -d) && cp connectors/native-tulip/record.json "$demo/record.json"
TULIP_DEMO_KEY=demo-key TULIP_DEMO_SECRET=demo-secret ./target/debug/native-http-json --simulate 127.0.0.1:18947 connectors/native-tulip "$demo/record.json" --require-basic env:TULIP_DEMO_KEY env:TULIP_DEMO_SECRET
```

It prints `READY http://127.0.0.1:18947/api/v3/`. In a second window:

```powershell
$auth = 'Basic ' + [Convert]::ToBase64String([Text.Encoding]::ASCII.GetBytes('demo-key:demo-secret'))
Invoke-RestMethod -Headers @{Authorization=$auth} 'http://127.0.0.1:18947/api/v3/tables/T1/records?offset=0&limit=100'
```

```sh
curl -s -u demo-key:demo-secret 'http://127.0.0.1:18947/api/v3/tables/T1/records?offset=0&limit=100'
```

You see one record:
`[{"id":"WO-1001","_sequenceNumber":1,"_createdAt":"2026-10-07T17:01:20-04:00","_updatedAt":"2026-10-07T17:05:02-04:00"}]`.
To see the table definitions instead, start the stand-in with
`--settings settings-tables.json` and a copy of
`connectors/native-tulip/tables.json` as the record file; then
`.../api/v3/tables?offset=0&limit=100` lists the table `T1` with its
`columns`. That is where you look up what a table's own columns mean before
mapping any. Stop with Ctrl+C. This inspection stores nothing.

For a real instance the endpoint is `https://your-instance.tulip.co/api/v3/`,
collect with `connectors/native-tulip/real-settings.json` (HTTP Basic from
`env:TULIP_API_KEY` and `env:TULIP_API_SECRET`), and the key needs only the
`tables:read` scope. Each table gets its own copy of the settings with its own
`scope` and its `table_id` under `vars`. With an account API key, put
`"w","DEFAULT"` (your workspace) before `"tables"` in `list_path`.

## The other direction: Tulip reading Kyubi's MQTT

**Not proven on a real Tulip, and the Tulip side is unconfirmed.** Tulip's
pages on MQTT connectors (`support.tulip.co/docs/mqtt-connectors`,
`.../build-your-first-mqtt-connector`) could not be opened from the build
sandbox; only search-result summaries of them were seen. Check each step
against those pages. What exists on the Kyubi side today:

1. Run Kyubi with its MQTT JSON output, as in `docs/getting-started.md`
   section 11. Each mapped point publishes readable JSON on a `.../state`
   topic, for example
   `kokonoe/gis/pbg/mixing-area/u200/tk-201/level/state`. Read one with
   `mosquitto_sub -h <broker> -p <port> -t 'kokonoe/#' -v` so you know the
   exact JSON before configuring Tulip.
2. The broker must be reachable from Tulip. Per the search summaries, a broker
   that is not on the public internet needs a Tulip On-Prem Connector Host
   (a recent version is needed for MQTT data sources). Use TLS and a broker
   user for Tulip that can only subscribe.
3. In Tulip, create an MQTT data source for that broker, then subscribe to the
   `.../state` topics (or map them to machine attributes). How Tulip extracts
   a value from the JSON payload is in Tulip's MQTT pages, which were not
   readable here.

## What goes wrong

- Missing or wrong key or secret: the stand-in answers `401` (try `curl`
  without `-u`). Collection stops with `HTTP 401: Tulip refused the API key
  and secret ... tables:read scope`, and nothing is marked sent. Check that
  both `env:` references name variables holding a valid key and its secret.
- A page larger than the 100 asked for is refused. No sort is sent (the
  documented default order is oldest first): records added or deleted while a
  table is read can be repeated (recognised) or missed in that pass; the next
  snapshot sees them.
- Two tables in one `scope`: both can hold the same `id`, and their records
  would look like revisions of each other. Give each table its own scope.
- Every column of your table except `id` shows as an `Unmapped` proposal. That
  is expected: column meanings are your plant's, not Tulip's.
- A record id that starts or ends with a space shows as a format change and is
  kept exactly as sent, never trimmed.
- Any write is refused: `POST`, `PUT`, `PATCH` or `DELETE` gets `405`. Kyubi
  never sends one.
- These are snapshots, not complete change history; deleted records are not
  seen.
