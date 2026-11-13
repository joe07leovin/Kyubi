# Read eMaint work orders without changing eMaint

Think of a reception desk that hands you a visitor badge and tells you which
building to walk to. You show the badge at that building's door, ask for the
list of jobs, and copy it as it is. You never move a job card. eMaint works
that way: a login returns a token (the badge) and the address of your
company's server (the building), and work orders are asked for with a query.

eMaint is a **profile**, not a program of its own: the folder
`connectors/native-emaint` holds the login, the query, the paging, the field
tables and the citations as data, and the generic `native-http-json`
package reads them.

**Not proven on a real system.** It was built only from the reviewer's notes
on the vendor's public reference "eMaint X4 API v2" (<https://api.x4.emaint.com/>);
anything not in those notes is unmapped or not built. Details are in
`connectors/native-emaint/README.md` and `citations.json`.

**It cannot collect yet.** eMaint asks for records with a POST query. The
generic package plans it and the stand-in answers it, but Kyubi's shared read
transport sends GET only, so collection stops before any request and says so.
That gap is with the main lane. Everything below still works.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.

Windows PowerShell (name your interpreter explicitly; a bare `python` can pick
an old one):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-rest-business
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-emaint
```

Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-rest-business
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-emaint
```

Expect, at both depths:

```text
SKIP native-emaint/short: native-http-json exited 1: This profile reads with a POST query. Its body is planned (see --plan), but the shared read transport (kyubi-ingest-json http_read) sends GET only and its read plan has no body, so nothing is sent. Gap reported to the main lane; no request was made
```

The shared business suite does run for eMaint (login, query body, decode and
mapping, through a test-only loopback client):

```sh
KYUBI_HTTP_JSON_SUITE=native-emaint:0 cargo test -p native-http-json --test conformance -- --skip every_profile_passes_the_shared_suite
```

(On PowerShell set `$env:KYUBI_HTTP_JSON_SUITE = "native-emaint:0"` first.)

```text
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; ...
```

See the query a page sends (on Windows `.\target\debug\native-http-json.exe`):

```sh
./target/debug/native-http-json --plan connectors/native-emaint/settings.json
```

```text
{"body":{"columns":"WO,WO_TYPE,DATE_WO,ADDDATE,TIME,ADDUSER,COMPID,BRIEF_DESC,WORK_DESC,WORKSTATUS,STATTYPE,ASSIGNID","count":100,"offset":0,"sortBy":[{"dir":"asc","field":"WO"}],"table":"WORK"},"login":["GetLoginToken"],"method":"POST","path":["getAnyData"],"query":[]}
```

Add `100` at the end for the second page (`"offset":100`).

Start the stand-in, requiring a user, a password and the `XT-UserAgent` at
login (all named by reference; nothing secret is typed on its command line).
PowerShell:

```powershell
$demo = New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$record = Join-Path $demo.FullName 'record.json'
Copy-Item connectors/native-emaint/record.json $record
$env:EMAINT_DEMO_USER = 'demo'; $env:EMAINT_DEMO_PASSWORD = 'demo-pass'; $env:EMAINT_DEMO_AGENT = 'kyubi-read-only'
.\target\debug\native-http-json.exe --simulate 127.0.0.1:18949 connectors/native-emaint $record --login-require username env:EMAINT_DEMO_USER --login-require password env:EMAINT_DEMO_PASSWORD --login-require XT-UserAgent env:EMAINT_DEMO_AGENT
```

Linux:

```sh
demo=$(mktemp -d) && cp connectors/native-emaint/record.json "$demo/record.json"
EMAINT_DEMO_USER=demo EMAINT_DEMO_PASSWORD=demo-pass EMAINT_DEMO_AGENT=kyubi-read-only ./target/debug/native-http-json --simulate 127.0.0.1:18949 connectors/native-emaint "$demo/record.json" --login-require username env:EMAINT_DEMO_USER --login-require password env:EMAINT_DEMO_PASSWORD --login-require XT-UserAgent env:EMAINT_DEMO_AGENT
```

It prints `READY http://127.0.0.1:18949/`. In a second window, log in
(`Invoke-RestMethod -Headers @{...}` on PowerShell):

```sh
curl -s -H 'username: demo' -H 'password: demo-pass' -H 'XT-UserAgent: kyubi-read-only' http://127.0.0.1:18949/GetLoginToken
```

```text
{"message":"","serverUrl":"http://127.0.0.1:18949","token":"simulated-session-token","valid":true}
```

Then ask the returned server for work orders, with the token:

```sh
curl -s -X POST -H 'Authorization: Bearer simulated-session-token' -H 'Content-Type: application/json' \
  -d '{"table":"WORK","columns":"WO,WO_TYPE,DATE_WO,ADDDATE,TIME,ADDUSER,COMPID,BRIEF_DESC,WORK_DESC,WORKSTATUS,STATTYPE,ASSIGNID","sortBy":[{"field":"WO","dir":"asc"}],"offset":0,"count":100}' \
  http://127.0.0.1:18949/api/v2/getAnyData
```

```text
{"data":{"WORK":[{"WO":"1001",...},{"WO":"1002",...}]},"message":"","valid":true}
```

(The second work order comes from `connectors/native-emaint/records.json`.)
Stop with Ctrl+C. This inspection stores nothing.

For a real eMaint: the endpoint is the login host (the reference's host is
`https://api.x4.emaint.com/`; check it), set `EMAINT_USERNAME` and
`EMAINT_PASSWORD` for the collecting process, put the `XT-UserAgent` value your
eMaint administrator gives you in the settings, and list your server's
`https://` origin in `login.servers`. Assets are
`connectors/native-emaint/settings-assets.json` with `mapping-assets.json`.

## What goes wrong

- Wrong user or password: the login answers `401` (try the `curl` above with
  another password). Collection stops with `Login refused. HTTP 401: eMaint
  refused the login: check the username and password references and the
  XT-UserAgent value (reference: https://api.x4.emaint.com/)`. Nothing is
  retried.
- A data call without a valid token: `405` with
  `{"message":"Authentication failure","valid":false}` (try the second `curl`
  with `Bearer stale`). Kyubi shows the profile's explanation naming the
  reference. How an expired token answers is not documented; the next
  collection logs in again.
- `403`: the user may not read that table; Kyubi says so and stops.
- An answer with `"valid": false` is refused with eMaint's own message.
- A login that names a server that is not `https://`, or not in
  `login.servers`, is refused before any data call; the token is never sent
  there.
- Every field except the documented dates and the id is checked for presence
  only, because the notes give no types or meanings. A field not in the
  profile shows as `Unmapped`; an id sent as a number would show as a `Type`
  proposal. Records are always kept raw.
- These are whole snapshots sorted on the id; no change history, no
  deletions. The sort direction value `asc` is not in the notes: check it
  against the reference before trusting the order.
