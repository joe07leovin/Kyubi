# Read business records from any JSON web API

Think of a librarian handed a catalogue in a language they do not know. You
give them a card that says where the list of entries is on each page, which
line is the entry number, how to turn to the next page and which door to knock
on first. They copy every entry exactly, translate only the lines you gave them
a dictionary for, and mark every other line "not translated" instead of
guessing. They never write in the catalogue.

`native-rest-business` is that librarian; the card is a **profile folder**.
The package knows no vendor. IBM Maximo, Tulip and eMaint are each a folder of
data (`connectors/native-maximo`, `connectors/native-tulip`,
`connectors/native-emaint`) over this one package, and
`connectors/native-rest-business` is its own small demo. What a profile can
say is listed in `connectors/native-rest-business/README.md`: the list path,
fixed query parameters or a POST query body, where the records are, the id,
the paging style (none, next link, page number, offset, with or without a
stated position or total), headers (plain, `env:` references, HTTP Basic), a
login that returns a token and a server address, and the refusal codes the far
side documents with what to tell you.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
Windows PowerShell (use your own Python 3.11+ path if it differs; a bare
`python` can pick an old interpreter):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-rest-business
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-rest-business
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --case native-rest-business
```

The rehearsal builds the package, runs the shared business suite over every
profile folder (`test result: ok. 57 passed`: 14 named mismatch checks for
each of the four profiles, and a check that no profile folder is left out),
starts the demo record system with three records served two per page
(`?page=N&size=2`), installs the package into temporary state, collects,
restarts and collects again without adding copies. Then it edits one record
while the simulator runs. Expect, among other lines:

```text
Rename source field: EQ-001: snapshot inspected (delivery not yet confirmed)
Proposal /name: Missing; raw field retained; mapping unchanged
Proposal /display_name: Unmapped; raw field retained; mapping unchanged
EQ-002: snapshot inspected (delivery not yet confirmed)
EQ-003: snapshot inspected (delivery not yet confirmed)
Durably acknowledged: 3 in 3 pages; snapshot only, not complete change history
Add unmapped field: EQ-001: snapshot inspected (delivery not yet confirmed)
...
Proposal /field_from_source: Unmapped; raw field retained; mapping unchanged
...
PASS native-rest-business/short
PASS native-rest-business/deep
```

"3 in 3 pages" is two full pages and the empty page that ends the walk. The
same rehearsal for each vendor profile is `--case native-maximo`,
`--case native-tulip` and `--case native-emaint` (see their tutorials).

To see the request a profile sends without sending it:

```sh
./target/debug/native-rest-business --plan connectors/native-rest-business/settings.json 2
```

```text
{"body":null,"login":null,"method":"GET","path":["records"],"query":[{"name":"page","value":"2"},{"name":"size","value":"2"}]}
```

(On Windows: `.\target\debug\native-rest-business.exe --plan ...`.)

To look at the simulator yourself, copy the editable record and start it with
the profile folder on an unused port. PowerShell:

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-rest-business/record.json $record
.\target\debug\native-rest-business.exe --simulate 127.0.0.1:18948 connectors/native-rest-business $record
```

Linux:

```sh
demo=$(mktemp -d) && cp connectors/native-rest-business/record.json "$demo/record.json"
./target/debug/native-rest-business --simulate 127.0.0.1:18948 connectors/native-rest-business "$demo/record.json"
```

It prints `READY http://127.0.0.1:18948/`. In a second window
(`Invoke-RestMethod` on PowerShell, `curl -s` on Linux):

```sh
curl -s "http://127.0.0.1:18948/records?page=2&size=2"
```

```text
{"items":[{"id":"EQ-003","name":"Dosing pump","modified":"2026-11-13T10:10:00Z","pressure":"3.25","unit":"kPa"}],"page":2}
```

The simulator answers whatever the profile's settings describe: give
`--settings other.json` with another paging style and it serves that style.
Add `--require Authorization env:DEMO_TOKEN` to require a header holding the
value of that environment variable. Editing the record file changes the next
response; the simulator answers no other method (`405 Method Not Allowed`).
Stop it with Ctrl+C. This inspection seals nothing.

## What goes wrong

- A required page parameter is missing or wrong: the far side answers an error
  status and collection stops before moving its position; nothing is marked
  sent. A status the profile documents under `refusals` is shown with the
  profile's explanation (for example "the API key is missing, wrong, revoked or
  expired"); any other status is shown as it is. Nothing is retried.
- A secret typed into settings instead of `env:NAME` is refused before any
  request; a header may hold a plain `value` only when it is not a secret.
- The far side ignores the page parameter and returns the same page again:
  the walk stops with "business traversal repeated a cursor". A walk longer than
  the policy allows stops with "exceeded its page or byte budget". Raise
  `[traversal] pages` only after checking the far side really has that many pages.
- An answer whose stated position is not the one asked for, a page larger than
  asked for, a page that contradicts a stated total, a record without its
  revision field (when `revision` is set), a malformed id, or an answer without
  the profile's `accept` value is refused for the whole page; no id, revision
  or position is invented.
- A login that answers a server address that is not HTTPS, or not in the
  profile's `servers` list, is refused before any data call.
- A profile that reads with a POST query (eMaint) stops before any request:
  this build plans the body (`--plan` shows it) but the shared transport sends
  GET only. That gap is with the main lane.
- Field changes on the far side never change the mapping: each shows as a
  proposal and the raw record is kept. Edit `mapping.json` after review; the
  changed mapping is a new profile digest.
- A native revision must change whenever the record changes. If the far side
  changes a record and keeps its revision, the second copy is refused as a
  conflict, never overwritten; leave `revision` empty to use content hashes.

These are snapshots: a deleted record is not detected and changes between two
collections are not seen. The demo is proven only against the loopback
simulator.
