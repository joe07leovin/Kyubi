# Read openMAINT records with the generic reader

Think of a photocopier at the maintenance office: it copies the asset cards and
work-order sheets exactly as they are, with a stamp saying which cabinet they
came from, and never writes on the originals. Kyubi reads one openMAINT
(CMDBuild REST v3) class of cards, or one workflow such as corrective
maintenance, and hands each record to its durable log. It uses a session you
provisioned; when that session has expired it stops and says so, and it never
logs in, renews the session or retries.

openMAINT is a **profile**, not a program of its own: the folder
`connectors/native-openmaint` holds the request, paging, session header,
checks and field table as data, and the generic `native-http-json` package
reads them. The records it produces from the older Python runner's frozen test
responses are identical, so a record already sealed by the old runner is
recognised, not stored twice.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
On Windows PowerShell, name your interpreter explicitly (a bare `python` can
pick an old interpreter):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-openmaint
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-openmaint
```

On Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --case native-openmaint
```

The rehearsal starts a loopback server shaped by the profile's own settings
that accepts only the fixture session, reviews and installs the generic
package, runs the shared business checks over every profile (`native-openmaint/settings.json: 14 shared cases passed`, then `All profile parts: 128 shared cases passed`),
collects the `DemoAsset` card twice (the repeat seals nothing new) and then
edits the card on the running server; the second edit keeps the first, so its
earlier proposals repeat. Expect, among the output:

```text
Rename source field: 1: snapshot inspected (delivery not yet confirmed)
Proposal /Description: Missing; raw field retained; mapping unchanged
Proposal /NewDescription: Unmapped; raw field retained; mapping unchanged
Durably acknowledged: 1 in 1 pages; snapshot only, not complete change history
Add unmapped field: 1: snapshot inspected (delivery not yet confirmed)
Proposal /Description: Missing; raw field retained; mapping unchanged
Proposal /NewDescription: Unmapped; raw field retained; mapping unchanged
Proposal /field_from_source: Unmapped; raw field retained; mapping unchanged
Durably acknowledged: 1 in 1 pages; snapshot only, not complete change history
PASS native-openmaint/short
PASS native-openmaint/deep
```

The proof that the records match the old runner is a test:
`cargo test -p native-http-json --test main -- answer_key::` (inside the same
`build_setup.py --` prefix) prints `test result: ok. 7 passed`. With
`KYUBI_TEST_PLUGIN_PYTHON` set to your interpreter, one of those tests also
runs the old Python connector live and compares unusual numbers, text and
workflow records field by field.

To see the request a page sends without sending it (on Windows
`.\target\debug\native-http-json.exe`):

```sh
./target/debug/native-http-json --plan connectors/native-openmaint/settings.json '{"class":"DemoAsset","limit":2,"offset":2}'
```

```text
{"body":null,"login":null,"method":"GET","path":["classes","DemoAsset","cards"],"query":[{"name":"start","value":"2"},{"name":"limit","value":"2"}]}
```

To look at one page yourself, start the simulator in one window with the
fixture session (Linux shown; on Windows set `$env:OPENMAINT_SESSION` first and
use `target\debug\native-http-json.exe`):

```sh
OPENMAINT_SESSION=fixture-session ./target/debug/native-http-json --simulate 127.0.0.1:18946 connectors/native-openmaint connectors/native-openmaint/record.json --require CMDBuild-Authorization env:OPENMAINT_SESSION
```

It prints `READY http://127.0.0.1:18946/openmaint/services/rest/v3/`. In a
second window:

```sh
OPENMAINT_SESSION=fixture-session ./target/debug/native-http-json --preview ./target/debug/native-http-json http://127.0.0.1:18946/openmaint/services/rest/v3/ connectors/native-openmaint/settings.json connectors/native-openmaint/mapping.json
```

Expect `{"entity_kind":"cmdbuild.card.DemoAsset","has_more":false,"instance":"maint-assets","page_records":1,"scope":"demo-plant"}`.
Preview reads one page and delivers nothing. Stop the simulator with Ctrl+C.

## Point it at a real openMAINT

Copy `connectors/native-openmaint/settings.json` (cards) or
`settings-instances.json` (workflow instances) and set: `scope` to a name for
that server's dataset (a different server needs a different scope),
`vars.class` to a class or workflow that really exists there (`DemoAsset` is a
placeholder; the laptop demo has the workflow `CorrectiveMaint`, as in
`real-settings.json`), and the `CMDBuild-Authorization` header's `reference` to
the `env:NAME` that will hold the session (change the 401 message to match).
Sign in to openMAINT yourself and put the session id in that variable; never
put it in a file. The endpoint is the URL ending in `/services/rest/v3/`:
HTTPS, or plain HTTP only to a numeric loopback address such as `127.0.0.1`.
Then run `--preview` as above with that endpoint and file. With both variables
set, the `native-openmaint-real` smoke case reads the laptop demo twice;
without them it prints `SKIP`:

```sh
export KYUBI_OPENMAINT_ENDPOINT=http://127.0.0.1:8080/openmaint/services/rest/v3/
export OPENMAINT_SESSION=<session id from your sign-in>
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-openmaint-real
```

Adjust the port and path to your installation. That case was written but not
run where this profile was built (no openMAINT there); the field names in
`mapping.json` describe the simulator's placeholder class, so a real class
shows its own fields as `Unmapped` proposals, kept raw, until you map them.

## What goes wrong

- Expired or wrong session: `HTTP 401: openMAINT rejected the session: the
  session in env:OPENMAINT_SESSION is expired or invalid...`. One request was
  made, nothing was retried, no page past the last confirmed one was accepted.
  Sign in again, update the variable, run again.
- No session: `Missing credential env:OPENMAINT_SESSION: provide it before
  collecting; no request was made`.
- `HTTP 403`: the session's user may not read that class.
- `Page size 201 is outside the profile's limits (1..200)` or `Variable class
  does not have the form the profile allows`: the settings break openMAINT's own
  limits (stated under `policy` in the settings); nothing is sent.
- `Endpoint must end in /services/rest/v3/`: this profile speaks REST v3 only;
  CMDBuild's API v4 is a different contract.
- A failed response (`success` not `true`), changed shape, card of another
  class, repeated or non-integer `_id`, page larger than asked or a count that
  does not add up refuses that page; nothing is guessed and the stored position
  does not move. A later run resumes from the last confirmed page. Concurrent
  edits on the server can shift offsets; these are snapshots, not complete
  change history.
