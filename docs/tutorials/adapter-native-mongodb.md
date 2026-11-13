# Send evidence to MongoDB

This destination writes each sealed record from the log into a MongoDB
collection, one document per record. It works like filing letters in a cabinet
where every folder already carries its label: the label is the log and the
record's position (`_id` = `<log>:<sequence>`), so a letter filed twice lands in
the same folder and is never kept twice. Kyubi counts a record as sent only when
the server answers that the insert succeeded under the chosen write concern,
never when the bytes merely leave the network card.

Each document holds:

- `_id`: `<log>:<sequence>`
- `log`: the log identity
- `seq`: the record's position (a 64-bit integer)
- `key`: the source channel of a reading or gap (the log identity for other records)
- `kind`: the record type code
- `evidence`: the exact sealed record bytes (binary)

Records go out in log order on one connection, as ordered inserts with one
insert in flight at a time; the server stops at the first refused document, so a
later record is never stored ahead of an earlier one. If Kyubi sends a batch
again after a restart, the server reports the documents it already has as
duplicate keys; Kyubi reads each one back and accepts it only when it is the
identical document.

The connection is plain MongoDB without TLS. Use it on an isolated network or
through a tunnel. Point it at the primary of a replica set or at a mongos; one
server address, no topology discovery.

## Try it

The package brings its own loopback MongoDB simulator, so you need no MongoDB
server for this check. On Linux or macOS, from this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-mongodb
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-mongodb
```

In Windows PowerShell, with your Python 3.11+ executable:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-mongodb
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-mongodb
```

The build ends with `Built declared smoke artifacts`. The second command starts
the simulator, installs the package into disposable state, feeds it from the
starter source, takes the source away and back, restarts the collector and
compares what the simulated server stored with the log. Expect:

```text
PASS native-mongodb/short
PASS native-mongodb/deep
```

The simulator announces MongoDB `7.0.14`; `status` shows it next to the label
`MongoDB server`.

For the deeper check against a real server (`mongo:7.0.14`), Docker must be
running. A separate reader polls the collection in sequence order and compares
the stored evidence with the log; the case also checks that a failed login is
reported as a failure, not as sent:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --build-only --case native-mongodb-server
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case native-mongodb-server
```

Expect `PASS native-mongodb-server/short` and `PASS native-mongodb-server/deep`.

## Settings

- **Server**: `host:port`, for example `127.0.0.1:27017`. No `mongodb://`, no
  credentials, no list of hosts.
- **Database** and **Collection**: where the documents go, for example `kyubi`
  and `evidence`. MongoDB creates them on the first insert.
- **Write concern**: `majority` (default) waits until most replica set members
  have journaled the insert; `1` waits for the primary's journal only.
- **Authentication**: `none`, or `scram-sha-256` with username and password
  references such as `env:MONGO_USER` and `env:MONGO_PASSWORD`; the values are
  never written into settings. Names and passwords must be printable ASCII.
  SCRAM-SHA-256 needs MongoDB 4.0 or later.
- **Authentication database**: where the user is defined, usually `admin`.
- **Layout** (optional): the name of your own layout document in the package's
  reviewed data (never a path); empty uses the shipped names. See "Names the receiver sees" below.

## Names the receiver sees

Every document has `_id` and the fields `log`, `seq`, `key`, `kind` and
`evidence`.
The names your receiver sees are not fixed in the program: they come from a small
layout file, the same idea as a database table layout. The package ships
`connectors/native-mongodb/layout.toml`, which gives the names listed above. Each entry is one
document field name and the record field it carries:

```toml
[[output]]
name = "log"
field = "log"
[[output]]
name = "seq"
field = "sequence"
[[output]]
name = "key"
field = "key"
[[output]]
name = "kind"
field = "kind"
[[output]]
name = "evidence"
field = "evidence"
```

To use your own names, copy that file, rename, reorder or drop entries, and add the
copy to the package's reviewed data as in "Use your own published names and reader
profile" (docs/tutorials/022-your-own-names.md): either in place of `layout.toml`, or
under its own name, which you then put in the **Layout** setting. Fields you can name: `log`, `sequence`, `key`, `kind`, `evidence`, `source_time`, `observed_time` (times in milliseconds since 1970, null when a record has none).
`evidence` and `sequence` are required; `_id` stays `<log>:<sequence>` so a replay is recognised. Keep one layout per collection: a replay is compared with the stored document. Leave the setting empty for the shipped names. A layout is refused, with its
cause, when it uses a name twice, names a field twice, asks for a field that does not
exist, drops evidence or sequence, or uses `_id`, a leading `$` or a dot.

## When something goes wrong

The destination shows as down in `status`, with the cause, and nothing after the
last confirmed record is marked sent. Kyubi retries the same records later.

- `MongoDB refused the login: Authentication failed. (AuthenticationFailed 18)`:
  wrong username, password or authentication database.
- `MongoDB server ... is not a writable primary`: the address is a secondary.
  Use the primary or a mongos.
- `MongoDB did not confirm the write concern ...: ... (WriteConcernFailed 64)`:
  the insert reached the primary but not enough members confirmed it in time.
  Kyubi sends the batch again; the stored documents then count as duplicates
  of themselves.
- `MongoDB refused record <log>:<sequence>: ...; nothing after it counts as sent`:
  the server refused that document, for example a collection validator.
- `Collection ... already holds a different document with _id ...`: something
  else wrote a document with that `_id`. Kyubi never overwrites it; empty the
  collection or choose another one.
- `Peer MongoDB server announced 3.4.24; ... minimum Some("3.6.0") ...`: the
  server is older than 3.6, which has no OP_MSG commands. The destination stops
  instead of retrying.
- `delivery confirmation deadline exceeded`: the server did not answer within
  half the delivery deadline (15 s). The connection is dropped and opened again.
