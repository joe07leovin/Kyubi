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
- **Authentication**: `none`, `password` (username and password references) or
  `token` (a token reference). References look like `env:NATS_TOKEN`; the value
  itself is never written into settings.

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
- `delivery confirmation deadline exceeded`: the stream did not sign within half
  the delivery deadline (15 s). The connection is dropped and opened again.

The stream forgets message ids after its duplicate window (two minutes by
default). A replay after a longer outage can store a second, byte-identical
copy; readers can drop it by the `Nats-Msg-Id` header.
