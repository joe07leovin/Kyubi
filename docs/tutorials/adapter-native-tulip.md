# Read Tulip Tables without changing Tulip

Think of photocopying a clipboard on the shop floor: you take a copy of every
sheet as it is, and the clipboard stays where it was, untouched. Kyubi reads a
Tulip Table, keeps each record exactly as Tulip sent it, and gives the few
fields Tulip documents neutral names. The table's own columns (each plant
defines its own) stay in the record and are listed for you to review. Kyubi
never writes to Tulip.

**Not proven on a real system.** This was built from material Tulip publishes
(its Power Platform connector and its MCP server) and tried only against the
small Tulip stand-in that ships with it. Every request and field, with its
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

The rehearsal starts the Tulip stand-in, installs the package, runs the 14
mismatch checks (`test result: ok. 14 passed`), collects the record `WO-1001`,
restarts and collects it again without adding a copy. Then, while the stand-in
keeps running, it edits the record:

1. `_updatedAt` becomes `updatedAt`. Expect
   `Proposal /_updatedAt: Missing; raw field retained; mapping unchanged` and
   `Proposal /updatedAt: Unmapped; raw field retained; mapping unchanged`.
2. A column `station` is added. Expect
   `Proposal /station: Unmapped; raw field retained; mapping unchanged`.
3. After each change: `Durably acknowledged: 1; snapshot only, not complete change history`.
   It ends with `PASS native-tulip/short` and `PASS native-tulip/deep`.

To look at the stand-in yourself, copy its record and start it with an API key
and secret named by reference (neither is typed on its command line):

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-tulip/record.json $record
$env:TULIP_DEMO_KEY = 'demo-key'; $env:TULIP_DEMO_SECRET = 'demo-secret'
.\target\debug\native-tulip.exe --simulate 127.0.0.1:18947 $record tables=connectors/native-tulip/tables.json env:TULIP_DEMO_KEY env:TULIP_DEMO_SECRET
```

```sh
demo=$(mktemp -d) && cp connectors/native-tulip/record.json "$demo/record.json"
TULIP_DEMO_KEY=demo-key TULIP_DEMO_SECRET=demo-secret ./target/debug/native-tulip --simulate 127.0.0.1:18947 "$demo/record.json" tables=connectors/native-tulip/tables.json env:TULIP_DEMO_KEY env:TULIP_DEMO_SECRET
```

It prints `READY http://127.0.0.1:18947/api/v3/`. In a second window:

```powershell
$auth = 'Basic ' + [Convert]::ToBase64String([Text.Encoding]::ASCII.GetBytes('demo-key:demo-secret'))
Invoke-RestMethod -Headers @{Authorization=$auth} 'http://127.0.0.1:18947/api/v3/tables/T1/records?limit=10'
```

```sh
curl -s -u demo-key:demo-secret 'http://127.0.0.1:18947/api/v3/tables/T1/records?limit=10'
```

You see one record:
`[{"id":"WO-1001","_sequenceNumber":1,"_createdAt":"2026-10-07T17:01:20-04:00","_updatedAt":"2026-10-07T17:05:02-04:00"}]`.
`.../api/v3/tables?limit=10` lists the table `T1` with its `columns`; that is
where you look up what a table's own columns mean before mapping any.
`.../api/v3/w/DEFAULT/tables/T1/records?limit=10` is the same read the way an
account API key addresses it. Stop with Ctrl+C. This inspection stores nothing.

For a real instance the endpoint is `https://your-instance.tulip.co/api/v3/`,
the API key needs only the `tables:read` scope, and each table gets its own
settings file with its own `scope`, its `table_id` and `max_records`.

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
  without `-u`). Collection stops with
  `business source page could not be acquired or decoded`, and nothing is
  marked sent. Check that both `env:` references name variables holding a
  valid key and its secret.
- The table has more records than `max_records` (at most 99): the page is
  refused and nothing from it is delivered, instead of a cut-off copy. This
  package cannot page further yet (see the README, "Paging").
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
