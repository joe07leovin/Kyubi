# Send evidence to RabbitMQ

This adapter hands every sealed record to a RabbitMQ broker, in order, over plain
AMQP 0-9-1. It is like a registered letter: a record counts as sent only when the
broker signs for it (its publisher confirm). Until then Kyubi keeps it and sends
it again. A message the broker cannot place in any queue comes back unsigned and
is not counted as sent.

Each message carries the exact sealed record bytes as its body, is marked
persistent, and has its log and source channel in the `kyubi-log` and `kyubi-key`
headers and `<log>:<sequence>` as its message id. RabbitMQ does not remove
duplicates: after an interruption a record can arrive twice, always with the same
bytes, so readers should skip a message id they already have.

Settings: the broker address (`host:port`, usually port 5672; no TLS), virtual
host, exchange (empty means the default exchange, which routes by queue name),
routing key, and login. Password login uses SASL PLAIN with username and password
given as references such as `env:RABBITMQ_USER`, never as the values themselves.
Anonymous login needs a broker that offers ANONYMOUS (RabbitMQ 4.0 or later, set
by `anonymous_login_user`). Brokers older than 3.8.0 are refused.

## Try it

The package ships its own small broker simulator, so you can try it without
RabbitMQ. On Linux or macOS, from this checkout:

```sh
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case native-rabbitmq
```

On Windows PowerShell, with Python 3.13 at its standard per-user location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case native-rabbitmq
```

The build ends with `Built declared smoke artifacts`. The run starts the
simulator, reviews and installs the package into disposable state, collects from
the starter source, delivers to the simulator, restarts, and checks that every
record was confirmed once and in order (a repeat must have identical bytes).
Expect:

```text
PASS native-rabbitmq/short
PASS native-rabbitmq/deep
```

`status` shows the destination's peer as `RabbitMQ server` with the version the
broker announced (the simulator announces `4.1.0`).

The deeper check runs a real RabbitMQ broker in Docker (needs Docker and network
access to pull the image the first time) with an independent consumer that reads
the queue back:

```sh
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case native-rabbitmq-broker
```

```powershell
& $python tools/build_setup.py --docker -- python tools/smoke/run.py --no-build --case native-rabbitmq-broker
```

Expect `PASS native-rabbitmq-broker/short` and `PASS native-rabbitmq-broker/deep`.
That case also checks two failures on purpose: a missing exchange and a wrong
password.

## Through a shovel

Many plants publish to a broker on site and let RabbitMQ's Shovel plugin carry the
messages on to a central broker, like a courier between the plant's depot and head
office. Kyubi then sends to the plant broker as usual; nothing changes in its
settings. A record counts as sent when the plant broker signs for it; from there the
shovel is responsible. Use `ack-mode` `on-confirm` on the shovel (the default) so it
only lets go of a message once the central broker has signed for it.

At the central broker each message keeps its body, its `kyubi-log` and `kyubi-key`
headers and its message id, and may gain the shovel's own headers (`x-shovelled`,
`x-shovelled-timestamp`). When the shovel's link breaks just after it handed a
message over, the shovel hands it over again: the central queue can hold the same
record twice. The copies have the same message id and the same body bytes, so
readers skip a message id they already have, exactly as after a Kyubi restart.

The check with two real brokers and a shovel between them, whose link is cut once
while records flow (needs Docker):

```sh
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case native-rabbitmq-shovel
```

```powershell
& $python tools/build_setup.py --docker -- python tools/smoke/run.py --no-build --case native-rabbitmq-shovel
```

An independent consumer at the central broker counts every record; the run checks
that each one arrived, in order, and that any repeat has identical bytes. Expect
`PASS native-rabbitmq-shovel/short` and `PASS native-rabbitmq-shovel/deep`. Each cut
is described in `shovel-evidence.json` in the run's evidence folder.

## Names the receiver sees

Every message carries the headers `kyubi-log` (the log) and `kyubi-key` (the
source channel).
The names your receiver sees are not fixed in the program: they come from a small
layout file, the same idea as a database table layout. The package ships
`connectors/native-rabbitmq/layout.toml`, which gives the names listed above. Each entry is one
header table name and the record field it carries:

```toml
[[output]]
name = "kyubi-log"
field = "log"
[[output]]
name = "kyubi-key"
field = "key"
```

To use your own names, copy that file, rename, reorder or drop entries, and add the
copy to the package's reviewed data as in "Use your own published names and reader
profile" (docs/tutorials/022-your-own-names.md): either in place of `layout.toml`, or
under its own name, which you then put in the **Layout** setting. Fields you can name: `log`, `key`, `sequence`, `kind`, `source_time`, `observed_time` (the sequence and times as 64-bit integers, times in milliseconds since 1970 and left out when a record has none).
The body is always the sealed record and the message id stays `<log>:<sequence>`, so neither is in the layout. Leave the setting empty for the shipped names. A layout is refused, with its
cause, when it uses a name twice, names a field twice, asks for a field that does not
exist, or uses an `x-` name (those are read by the broker).

## When something goes wrong

The destination's diagnostic in `status` names the cause:

- `cannot reach 127.0.0.1:5672: ...` followed by the system's reason (for example
  connection refused): no broker listens there.
- `login with SASL PLAIN was refused: RabbitMQ closed the connection: 403 ACCESS_REFUSED - ...`:
  wrong username or password, or the user may not log in. The password is never shown.
- `server does not offer SASL ANONYMOUS login (offers: PLAIN AMQPLAIN)`: choose
  password login, or enable anonymous login on the broker.
- `RabbitMQ closed the connection: 530 NOT_ALLOWED - ...`: the user may not use that virtual host.
- `RabbitMQ closed the channel: 404 NOT_FOUND - no exchange 'x' in vhost '/'`:
  create the exchange first; the adapter never creates exchanges or queues.
- `RabbitMQ returned message <log>:<n> as unroutable (routing key k): 312 NO_ROUTE`:
  no queue is bound for that routing key. Nothing is counted as sent; delivery
  retries from the same record once a queue is bound.
- `RabbitMQ refused sequence <n> (basic.nack)`: the broker could not store the
  message (for example a full disk or a queue length limit that rejects new messages).
- `delivery confirmation deadline exceeded`: the broker did not confirm in time
  (for example while it blocks publishers on a memory or disk alarm).
- `Peer RabbitMQ server announced 3.7.0; package accepts [], minimum Some("3.8.0") ...`:
  the broker is too old.
