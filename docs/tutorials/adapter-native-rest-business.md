# Read business records from any JSON web API

Think of a librarian handed a catalogue in a language they do not know. You
tell them where the list of entries is on each page, which line is the entry
number, and how to turn to the next page. They copy every entry exactly,
translate only the lines you gave them a dictionary for, and mark every other
line "not translated" instead of guessing. They never write in the catalogue.

This adapter does that for an HTTP API that returns business records as JSON.
It only sends GET requests. Everything about the far side is operator data in
`connectors/native-rest-business/`:

- `settings.json`: the list path below the base URL (`list_path`), fixed query
  parameters (`query`), where the records are in a response (`records`, a JSON
  pointer to the array), the record id (`identity`) and optional native revision
  (`revision`; empty means a SHA-256 of the record bytes), the entity kind, the
  paging style, and an optional token by reference (`auth`).
- `mapping.json`: the table from far-side field names to neutral names. A field
  without a row stays in the raw record and is reported as unmapped.
- `policy.toml`: byte, page and time budgets. The page budget (`[traversal]
  pages`) bounds every paging walk.

Paging styles (`paging.style`):

| Style | Settings | Ends when |
|---|---|---|
| `none` | - | after one response |
| `next_link` | `next`: pointer to the next link; `origin`: allowed origin for absolute links | the link is null, absent or empty |
| `page` | `page_param`, `size_param`, `size`, `first`, `position`: pointer to the page number the response states | a page has no records |
| `offset` | `offset_param`, `limit_param`, `limit`, `position`: pointer to the offset the response states | a page has no records |

A token is given as `"auth":{"header":"Authorization","prefix":"Bearer","token":"env:NAME"}`;
the value is read from that environment variable when collecting and is never
written to a file or log.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
Windows PowerShell (use your own Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-rest-business
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-rest-business
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --case native-rest-business
```

The rehearsal starts a loopback record system with three records served two per
page (`?page=N&size=2`), reviews and installs the adapter into temporary state,
runs the 14 named mismatch checks (`test result: ok. 14 passed`), collects,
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

"3 in 3 pages" is two full pages and the empty page that ends the walk.

To look at the simulator yourself, copy the editable record and start it on an
unused port. PowerShell:

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-rest-business/record.json $record
.\target\debug\native-rest-business.exe --simulate 127.0.0.1:18946 $record page --also connectors/native-rest-business/records.json
```

Linux:

```sh
demo=$(mktemp -d) && cp connectors/native-rest-business/record.json "$demo/record.json"
./target/debug/native-rest-business --simulate 127.0.0.1:18946 "$demo/record.json" page --also connectors/native-rest-business/records.json
```

It prints `READY http://127.0.0.1:18946/`. In a second window
(`Invoke-RestMethod` on PowerShell, `curl -s` on Linux):

```sh
curl -s "http://127.0.0.1:18946/records?page=2&size=2"
```

```text
{"items":[{"id":"EQ-003","name":"Dosing pump","modified":"2026-11-13T10:10:00Z","pressure":"3.25","unit":"kPa"}],"page":2,"size":2}
```

Replace `page` with `none`, `next_link` (`?cursor=N`, the response carries
`links.next`) or `offset` (`?offset=N&limit=L`) to serve the other styles. Add
`--token env:DEMO_TOKEN` to require `Authorization: Bearer` with the value of
that environment variable. Editing the record file changes the next response;
the simulator answers no other method (`405 Method Not Allowed`). Stop it with
Ctrl+C. This inspection seals nothing.

## What goes wrong

- A required page parameter is missing or wrong: the far side answers an error
  status and collection stops before moving its position; nothing is marked
  sent. The simulator answers `400 Bad Request` to `/records` without `page`.
- A token is missing or wrong: `401 Unauthorized`, collection stops the same way.
  A token typed into `settings.json` instead of `env:NAME` is refused before
  any request.
- The far side ignores the page parameter and returns the same page again:
  the walk stops with "business traversal repeated a cursor". A walk longer than
  the policy allows stops with "exceeded its page or byte budget". Raise
  `[traversal] pages` only after checking the far side really has that many pages.
- A `page` or `offset` response that does not state its position at the
  `position` pointer, a record without its revision field (when `revision` is
  set), or a malformed id is refused for the whole page; no id or revision is
  invented.
- A next link to another origin than `origin`, or to another resource than the
  list path, is refused. Next links whose query repeats a parameter name cannot
  be followed.
- Field changes on the far side never change the mapping: each shows as a
  proposal and the raw record is kept. Edit `mapping.json` after review.
- A native revision must change whenever the record changes. If the far side
  changes a record and keeps its revision, the second copy is refused as a
  conflict, never overwritten; leave `revision` empty to use content hashes.

These are snapshots: a deleted record is not detected and changes between two
collections are not seen. Proven only against the loopback simulator.
