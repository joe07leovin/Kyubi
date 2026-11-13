# Read openMAINT records with an installed package

Think of a photocopier at the maintenance office: it copies the asset cards and
work-order sheets exactly as they are, with a stamp saying which cabinet they
came from, and never writes on the originals. This package reads one openMAINT
(CMDBuild REST v3) class of cards, or one workflow such as corrective
maintenance, and hands each record to Kyubi's durable log. It uses a session
you provisioned; when that session has expired it stops and says so, and it
never logs in, renews the session or retries. It is the same reader the older
Python runner had, now an ordinary installed package: the records it produces
from the Python runner's frozen test responses are identical, so a record
already sealed by the old runner is recognised, not stored twice.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools.
On Windows PowerShell, name your interpreter explicitly:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-openmaint
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-openmaint
```

On Linux:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-openmaint
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-openmaint
```

The rehearsal starts a loopback server shaped like CMDBuild REST v3 that
accepts only the fixture session, reviews and installs the package, runs the
shared business checks (`test result: ok. 14 passed`), collects the
`DemoAsset` card twice (the repeat seals nothing new) and then edits the card
on the running server; the second edit keeps the first, so its earlier
proposals repeat. Expect, among the output:

```text
Rename source field: 1: snapshot inspected (delivery not yet confirmed)
Proposal /Description: Missing; raw field retained; mapping unchanged
Proposal /NewDescription: Unmapped; raw field retained; mapping unchanged
Durably acknowledged: 1; snapshot only, not complete change history
Add unmapped field: 1: snapshot inspected (delivery not yet confirmed)
Proposal /Description: Missing; raw field retained; mapping unchanged
Proposal /NewDescription: Unmapped; raw field retained; mapping unchanged
Proposal /field_from_source: Unmapped; raw field retained; mapping unchanged
Durably acknowledged: 1; snapshot only, not complete change history
PASS native-openmaint/short
PASS native-openmaint/deep
```

The proof that the records match the old runner is a test:
`cargo test -p native-openmaint --test answer_key` (inside the same
`build_setup.py --` prefix) prints `test result: ok. 6 passed`. With
`KYUBI_TEST_PLUGIN_PYTHON` set to your interpreter, one of those tests also
runs the old Python connector live and compares unusual numbers, text and
workflow records field by field.

To look at one page yourself, start the simulator in one window (Linux shown;
on Windows use `target\debug\native-openmaint.exe` and `$env:OPENMAINT_SESSION`):

```sh
./target/debug/native-openmaint --simulate 127.0.0.1:18946 connectors/native-openmaint/record.json fixture-session
```

It prints `READY http://127.0.0.1:18946/openmaint/services/rest/v3/`. In a
second window:

```sh
OPENMAINT_SESSION=fixture-session ./target/debug/native-openmaint --preview ./target/debug/native-openmaint http://127.0.0.1:18946/openmaint/services/rest/v3/ connectors/native-openmaint/settings.json
```

Expect `{"entity_kind":"cmdbuild.card.DemoAsset","has_more":false,"instance":"maint-assets","page_records":1,"resource":"DemoAsset","scope":"demo-plant"}`.
Preview reads one page and delivers nothing. Stop the simulator with Ctrl+C.

## Point it at a real openMAINT

Copy `connectors/native-openmaint/settings.json` and set: `scope` to a name for
that server's dataset (a different server needs a different scope),
`resource` to `cards` or `process_instances`, `class_name` to a class or
workflow that really exists there (`DemoAsset` is a placeholder; the laptop
demo has the workflow `CorrectiveMaint`, as in `real-settings.json`), and
`session` to the `env:NAME` that will hold the session. Sign in to openMAINT
yourself and put the session id in that variable; never put it in a file.
The endpoint is the URL ending in `/services/rest/v3/`: HTTPS, or plain HTTP
only to a numeric loopback address such as `127.0.0.1`. Then run `--preview`
as above with that endpoint and file. With both variables set, the
`native-openmaint-real` smoke case reads the laptop demo twice; without them
it prints `SKIP`:

```sh
export KYUBI_OPENMAINT_ENDPOINT=http://127.0.0.1:8080/openmaint/services/rest/v3/
export OPENMAINT_SESSION=<session id from your sign-in>
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-openmaint-real
```

Adjust the port and path to your installation. That case was written but not
run where this package was built (no openMAINT there); the field names in
`mapping.json` describe the simulator's placeholder class, so a real class
shows its own fields as `Unmapped` proposals, kept raw, until you map them.

## What goes wrong

- Expired or wrong session: `openMAINT rejected the session (HTTP 401): the
  session in env:OPENMAINT_SESSION is expired or invalid...`. One request was
  made, nothing was retried, no page past the last confirmed one was accepted.
  Sign in again, update the variable, run again.
- No session: `Missing openMAINT session: provision one in env:OPENMAINT_SESSION`,
  before any request.
- `HTTP 403`: the session's user may not read that class.
- `Endpoint must end in /services/rest/v3/`: this package speaks REST v3 only;
  CMDBuild's API v4 is a different contract.
- A failed response, changed schema, card of another class, repeated `_id`,
  page larger than asked or a count that does not add up refuses that page;
  nothing is guessed and the stored position does not move. A later run
  resumes from the last confirmed page. Concurrent edits on the server can
  shift offsets; these are snapshots, not complete change history.
