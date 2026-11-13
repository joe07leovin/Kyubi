# Send evidence to NATS JetStream

This destination sends each sealed record from the log to a NATS server, where a
JetStream stream keeps it. It works like a registered letter: Kyubi counts a
record as sent only when the stream signs for it (its acknowledgement), never
when the bytes merely leave the network card. Records go out in log order on one
connection, each carrying its log, its source channel as a key and a message id.
If a batch is sent twice after a restart, the stream recognises the message ids
and keeps one copy.

The connection is plain NATS without TLS. Use it on an isolated network or
through a tunnel; a server that demands TLS is refused with a clear message.

## Try it

The package brings its own loopback JetStream simulator, so you need no NATS
server for this check. On Linux or macOS, from this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case native-nats
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-nats
```

In Windows PowerShell, with your Python 3.11+ executable:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case native-nats
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-nats
```

The build ends with `Built declared smoke artifacts`. The second command starts
the simulator, installs the package into disposable state, feeds it from the
starter source, takes the source away and back, restarts the collector and
compares what the simulated stream stored with the log. Expect:

```text
PASS native-nats/short
PASS native-nats/deep
```

The simulator announces NATS server `2.10.22`; `status` shows it next to the
label `NATS server`.

For the deeper check against a real NATS server (`nats:2.10.22` with JetStream),
Docker must be running. That case also checks that a subject no stream captures
is reported as a failure, not as sent:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --build-only --case native-nats-server
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case native-nats-server
```

Expect `PASS native-nats-server/short` and `PASS native-nats-server/deep`.

## Settings

- **Server**: `host:port` of the NATS server, for example `127.0.0.1:4222`.
- **Subject**: the subject your JetStream stream captures, for example `evidence`.
  The stream must exist first; Kyubi does not create it.
- **Expected stream** (optional): the stream name. The server then refuses a
  message that would land in any other stream.
- **JetStream domain** (optional): leave it empty when the stream lives on the
  server you connect to. See "On a leaf node" below.
- **Authentication**: `none`, `password` (username and password references) or
  `token` (a token reference). References look like `env:NATS_TOKEN`; the value
  itself is never written into settings.
- **Client name**: the name this connection shows in the server's connection list
  (default `kyubi`).
- **Layout** (optional): the name of your own layout document in the package's
  reviewed data (never a path); empty uses the shipped names. See "Names the receiver sees" below.

## On a leaf node

Many plants run a small NATS server on site that joins a central server outward as
a *leaf node*, like a branch office that forwards the post to head office. Each
server can keep its own JetStream, told apart by a *domain* name (for example
`leaf` on site and `hub` in the centre).

To send to a stream that lives at the hub while Kyubi connects to the plant's
server: set **Server** to the plant server, **Subject** to a subject the hub
stream captures (no stream on the plant server may capture it too), and
**JetStream domain** to the hub's domain, `hub`. The record travels over the leaf
link like any other message; Kyubi counts it as sent only when the stream's
acknowledgement says it was stored in domain `hub`. While the link is down the
plant server has no stream for the subject, so the destination shows
`No responders` and Kyubi keeps the records and sends them again once the link is
back; a record that reached the hub just before the cut is recognised by its
message id.

The deeper check runs a hub and a leaf (`nats:2.10.22`, Docker needed), cuts the
link between them for a few seconds and checks that every record arrived at the
hub:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --build-only --case native-nats-leaf
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case native-nats-leaf
```

Expect `PASS native-nats-leaf/short` and `PASS native-nats-leaf/deep`.

## Names the receiver sees

Every message carries two headers of its own: `Kyubi-Log` (the log) and
`Kyubi-Key` (the source channel).
The names your receiver sees are not fixed in the program: they come from a small
layout file, the same idea as a database table layout. The package ships
`connectors/native-nats/layout.toml`, which gives the names listed above. Each entry is one
message header name and the record field it carries:

```toml
[[output]]
name = "Kyubi-Log"
field = "log"
[[output]]
name = "Kyubi-Key"
field = "key"
```

To use your own names, copy that file, rename, reorder or drop entries, and add the
copy to the package's reviewed data as in "Use your own published names and reader
profile" (docs/tutorials/022-your-own-names.md): either in place of `layout.toml`, or
under its own name, which you then put in the **Layout** setting. Fields you can name: `log`, `key`, `sequence`, `kind`, `source_time`, `observed_time` (times in milliseconds since 1970; left out when a record has none).
The payload is always the sealed record and `Nats-Msg-Id` stays NATS's own header, so neither is in the layout. Leave the setting empty for the shipped names. A layout is refused, with its
cause, when it uses a name twice, names a field twice, asks for a field that does not
exist, or uses a `Nats-` name, a `:` or a space.

## When something goes wrong

The destination shows as down in `status`, with the cause, and nothing after the
last signed-for record is marked sent. Kyubi retries the same records later.

- `No responders: no JetStream stream is bound to subject ...`: no stream
  captures that subject. Create the stream or fix the subject.
- `JetStream refused message ...: expected stream does not match`: the subject
  belongs to another stream than the one named in Expected stream.
- `NATS server refused the connection: Authorization Violation`: wrong or
  missing username, password or token.
- `JetStream is not enabled on NATS server ...`: start the server with JetStream
  (`-js`).
- `... requires TLS; this package speaks plaintext NATS only`: the server only
  accepts TLS clients.
- `Peer NATS server announced 2.1.0; ... minimum Some("2.2.0") ...`: the server
  is older than 2.2.0, which has no message headers. The destination stops
  instead of retrying.
- `Message ... was stored outside JetStream domain hub`: a stream in another
  domain (or on a server without a domain) captured the subject. Check the
  domain name and that only the hub stream captures the subject.
- `delivery confirmation deadline exceeded`: the stream did not sign within half
  the delivery deadline (15 s). The connection is dropped and opened again.

The stream forgets message ids after its duplicate window (two minutes by
default). A replay after a longer outage can store a second, byte-identical
copy; readers can drop it by the `Nats-Msg-Id` header.
