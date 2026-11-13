# Read messages from a NATS JetStream stream

NATS JetStream consume in reads the messages an existing JetStream stream already
keeps and records each one as a reading. It is like reading a library's ledger
with your own bookmark: Kyubi never stamps or removes an entry, it only remembers
where it stopped. It never acknowledges a message, never creates or changes the
stream, and other readers of the stream see it exactly as before.

One channel is one exact subject the stream keeps (for example
`plant.line1.temperature`, no wildcards). You declare how the data is meant to be
read: `bytes` (default), `utf8` or `json`. What is kept:

- the message data, byte for byte; data that is not valid text or JSON for the
  declared encoding is kept as `bytes` instead of being dropped or changed;
- the time the stream stored the message, as the source time.

Stored message headers are **not** kept. Connections are plaintext NATS only (no
TLS); use it on an isolated network. The server must be NATS 2.10.0 or later. Login
is none, username and password, or a token, always given as references such as
`env:NATS_TOKEN`, never typed in.

Kyubi reads through a temporary consumer it creates on the stream for each session
and the server removes afterwards. Three settings describe it, with these defaults:
**Client name** `kyubi-consume-in` (the name in the server's connection list),
**Consumer replicas** `1` (0 follows the stream's own replica count; at most 5) and
**Consumer storage** `memory` (or `file`). The stream itself is never created or
changed.

**It may repeat after a crash, it never skips.** Kyubi remembers the last message it
handed on only when it asks for the next ones. After a restart it continues from that
point, so a few messages may be read a second time; a repeat is the very same stream
message (same subject, bytes and stored time). The first time a source starts it reads
everything the stream still keeps.

## Try it

The package brings its own loopback JetStream server with a stream `plant` that gets a
counter on `plant.line1.temperature` and `plant.line1.count` (and on a third subject
nobody selected) every 10 ms. On Linux or macOS, in this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case nats-in
```

In Windows PowerShell (use your installed Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case nats-in
```

The build ends with `Built declared smoke artifacts`. The run installs the package
into disposable state, collects from the simulated server, stops the server for a few
seconds, restarts it, restarts the collector and verifies the log. Expect:

```text
PASS nats-in/short
PASS nats-in/deep
```

`status` and text `read` show the peer as `NATS server` with the version the server
announced (`2.10.22` for the simulator).

The deeper check runs the same steps against a real NATS server in Docker (it needs
Docker; the image is pulled once):

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case nats-in-server
```

Expect `PASS nats-in-server/short` and `PASS nats-in-server/deep`.

## On a leaf node

Many plants run a small NATS server on site that joins a central server outward as
a *leaf node*, like a branch office that forwards the post to head office. Each
server can keep its own JetStream, told apart by a *domain* name (for example
`leaf` on site and `hub` in the centre).

To read a stream that lives at the hub while Kyubi connects to the plant's server,
set **Server** to the plant server, **Stream** to the hub stream's name and
**JetStream domain** to the hub's domain, `hub`. Leave the domain empty for a stream
on the server you connect to. Each domain keeps its own read position, so the same
stream name in another domain is read from its own start.

While the leaf link is down the hub does not answer: the source link shows as down,
one disconnected gap is recorded per channel, and reading resumes from the stored
position when the link is back. It may repeat after a crash, it never skips.

The deeper check runs a hub and a leaf (`nats:2.10.22`, Docker needed), cuts the
link between them during the run and restores it:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case nats-in-leaf
```

Expect `PASS nats-in-leaf/short` and `PASS nats-in-leaf/deep`.

## When something goes wrong

- A stream that does not exist is refused when the connection opens, with
  `source configuration error`; Kyubi never creates streams. Check the `Stream`
  setting and that each channel subject is one the stream keeps.
- A wildcard subject (`*`, `>`), a server address with a user name or scheme, or a
  stream name or JetStream domain with a dot is refused as a configuration error.
- On a leaf node without the JetStream domain, the plant server's own JetStream
  answers that it has no such stream (`source configuration error`). With a domain
  no server has, nobody answers and the source stays down as unreachable. Check the
  domain name of the server the stream lives on.
- A server older than 2.10.0 is refused with the version it announced and the
  accepted range. A server that requires TLS or has JetStream switched off is refused
  as unsupported; wrong credentials stop the source with an authentication failure.
- An unreachable server shows the source link as down; one disconnected gap is
  recorded per channel, `still down` notes repeat, and reading resumes from where it
  stopped when the server answers.
- Gaps with cause `overflow` mean the stream's limits removed messages before Kyubi
  read them. The server does not say which subjects those were, so every selected
  channel gets one. `encode failure` means a message larger than 64 KiB.
- `FAIL ...; evidence ...` from the smoke run names the retained logs to inspect.
