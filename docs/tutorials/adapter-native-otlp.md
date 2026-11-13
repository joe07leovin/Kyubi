# Send evidence to OpenTelemetry

This destination sends each sealed record from the log to an OpenTelemetry
receiver (an OpenTelemetry Collector or any service that accepts OTLP logs over
HTTP) as one log record. It works like a parcel counter that stamps your receipt:
Kyubi counts a record as sent only when the receiver answers with an HTTP success
(2xx) and does not say it rejected any of the records, never when the bytes
merely leave the network card. A "partial success" reply that rejects even one
record counts as not sent.

Each log record carries the exact sealed bytes as its body (base64 in the JSON
encoding) and these attributes: `kyubi.log`, `kyubi.sequence`, `kyubi.key` (the
source channel) and `kyubi.kind`. Its time is the device time where the reading
has one; its observed time is when Kyubi received it. The resource carries
`service.name`. Records go out in log order, one export request at a time, posted
to `<receiver>/v1/logs` with `Content-Type: application/json`. Only the logs
signal and the JSON encoding are supported: no protobuf, no compression.

OTLP receivers do not remove duplicates. If a reply is lost, the same record is
sent again, byte for byte; readers can recognise it by `kyubi.log` and
`kyubi.sequence`. OTLP announces no receiver version, so `status` shows
"not announced" next to the label `OTLP/HTTP`.

## Try it

The package brings its own loopback OTLP receiver simulator, so you need no
collector for this check. On Linux or macOS, from this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-otlp
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-otlp
```

In Windows PowerShell, with your Python 3.11+ executable:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-otlp
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-otlp
```

The build ends with `Built declared smoke artifacts`. The second command starts
the simulator, installs the package into disposable state, feeds it from the
starter source, takes the source away and back, restarts the collector and
compares what the simulated receiver stored with the log. It also points the
destination at a wrong path and checks that the `HTTP 404` reply is reported as
a failure, not as sent. Expect:

```text
PASS native-otlp/short
PASS native-otlp/deep
```

There is no deeper Docker case for this destination: a stock collector keeps no
receipt per record that the check could compare with the log, so the loopback
simulator is the reference.

## Settings

- **Receiver**: the OTLP/HTTP base address, for example `http://127.0.0.1:4318`
  (the collector's usual HTTP port). `/v1/logs` is appended. No user name or
  password in the address; no query.
- **Service name**: the `service.name` resource attribute, `kyubi` by default.
- **Authentication header**: the header name for the reference below,
  `authorization` by default (some services use their own, such as an API-key
  header).
- **Authentication header value reference** (optional): a reference such as
  `env:OTLP_AUTH` whose value is the whole header value, for example
  `Bearer <token>`. It is sent only over `https`, or over `http` to a receiver on
  this machine. The value is never written into settings.

The package connects directly; it ignores proxy environment variables and does
not follow redirects.
- **Layout** (optional): the name of your own layout document in the package's
  reviewed data (never a path); empty uses the shipped names. See "Names the receiver sees" below.

## Names the receiver sees

Every log record carries the attributes `kyubi.log`, `kyubi.sequence`, `kyubi.key`
and `kyubi.kind`.
The names your receiver sees are not fixed in the program: they come from a small
layout file, the same idea as a database table layout. The package ships
`connectors/native-otlp/layout.toml`, which gives the names listed above. Each entry is one
log record attribute name and the record field it carries:

```toml
[[output]]
name = "kyubi.log"
field = "log"
[[output]]
name = "kyubi.sequence"
field = "sequence"
[[output]]
name = "kyubi.key"
field = "key"
[[output]]
name = "kyubi.kind"
field = "kind"
```

To use your own names, copy that file, rename, reorder or drop entries, and add the
copy to the package's reviewed data as in "Use your own published names and reader
profile" (docs/tutorials/022-your-own-names.md): either in place of `layout.toml`, or
under its own name, which you then put in the **Layout** setting. Fields you can name: `log`, `sequence`, `key`, `kind`.
The sequence is required: a receiver finds each record's place by it. The body and the record times are OTLP's own fields. The scope name (`kyubi`) is package data in `policy.toml`. Leave the setting empty for the shipped names. A layout is refused, with its
cause, when it uses a name twice, names a field twice, asks for a field that does not
exist, drops the sequence, or uses `service.name`.

## When something goes wrong

The destination shows as down in `status`, with the cause, and nothing after the
last confirmed record is marked sent. Kyubi retries the same records later.

- `OTLP receiver ...: cannot connect`: nothing listens at that address, or a
  firewall blocks it.
- `OTLP receiver refused records ... with HTTP 404`: the address is wrong; give
  the base address without `/v1/logs`.
- `... with HTTP 401` or `HTTP 403`: wrong or missing authentication header.
- `... with HTTP 400` or `HTTP 415`: the receiver does not accept OTLP JSON logs
  here.
- `OTLP receiver is busy (HTTP 503) ...; it will be sent again`: also for 429,
  502 and 504. The receiver's Retry-After is shown; Kyubi retries after its own
  delay.
- `OTLP receiver rejected 1 of records ...: <message>`: the receiver accepted
  the request but dropped a record (partial success). The whole request is sent
  again; records it already kept are stored a second time, byte for byte.
- `OTLP receiver sent an export reply that is not JSON`: the address answers,
  but not as an OTLP receiver.
- `delivery confirmation deadline exceeded`: the receiver did not answer within
  half the delivery deadline (15 s).
