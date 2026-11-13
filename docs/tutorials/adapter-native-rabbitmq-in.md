# Read messages from RabbitMQ queues

RabbitMQ consume in takes the messages other systems put into RabbitMQ queues and
keeps each one as a reading. It works like signing for parcels at a depot: the
depot keeps a parcel on its shelf until you sign for it, and Kyubi only signs once
it has carried the parcel inside. If Kyubi stops before signing, the depot hands the
same parcel out again later. So this source **may repeat after a crash, never skips**.

One channel is one existing queue. You declare how the message body is meant to be
read: `bytes`, `utf8` or `json`. What is kept:

- the message body, byte for byte; a body that is not valid text or JSON for the
  declared encoding is kept as `bytes` instead of being dropped or changed;
- the message's own `timestamp` property, when the publisher set one, as the source
  time;
- status `1` on a message the broker delivers a second time (redelivered): it may
  repeat a reading Kyubi already has.

The setting **Reading payload** chooses what a reading holds. `value` (the default)
keeps only the message body as described above; message headers and the message id
are **not** kept. `record` keeps one JSON object per message, always with the fields
in this order:

```json
{"queue":"readings","message_id":"plant:42","timestamp":1700000000,"headers":"...","body":"NDI="}
```

`headers` is the message's header table exactly as the broker sent it, and `body` the
exact body, both in base64; a missing message id, time or header table is `null`.
Channels then use encoding `json`. With `record`, a message that arrives again has the
same queue and `message_id`, so a repeat is recognisable. Connections are plaintext only
(no TLS); use it on an isolated network. Login is a username and password given as
references (for example `env:RABBITMQ_USER`), or anonymous where the broker allows it.
The broker must announce release 3.8.0 or newer.

A message is acknowledged to the broker only when Kyubi asks the package for the next
batch, never before. At most 256 messages are handed out unacknowledged at a time.
Queues are never created: a queue that does not exist is refused.

## Try it

The package brings its own loopback broker with a queue `counter` that receives a new
number every 10 ms. On Linux or macOS, in this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case rabbitmq-in
```

In Windows PowerShell (use your installed Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case rabbitmq-in
```

The build ends with `Built declared smoke artifacts`. The run installs the package
into disposable state, collects from the simulated broker, stops the broker for a few
seconds, restarts it, restarts the collector and verifies the log. Expect:

```text
PASS rabbitmq-in/short
PASS rabbitmq-in/deep
```

`status` and text `read` show the peer as `RabbitMQ server` with version `4.1.0`, the
release the broker announced.

The deeper check runs the same steps against a real RabbitMQ 4.1.0 broker in Docker
(it needs Docker; the image is pulled once). Its outage cuts the connection between
Kyubi and the broker, so the broker really hands unacknowledged messages out again:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case rabbitmq-in-broker
```

Expect `PASS rabbitmq-in-broker/short` and `PASS rabbitmq-in-broker/deep`.

## Through a shovel

Many plants move messages from a local broker to a central one with RabbitMQ's
Shovel plugin, like a courier who carries parcels from the plant's depot to the
head office. Point Kyubi at the queue the shovel fills and choose **Reading payload**
`record`. Two things differ from reading at the source:

- The shovel adds its own headers, such as `x-shovelled` (where the message came
  from) and `x-shovelled-timestamp` (when it was moved). They are kept inside
  `headers`, untouched; a header of any type, even one Kyubi does not know, never
  stops reading.
- When the shovel's link breaks just after it handed a message over, the shovel
  hands it over again. The second copy arrives as a new message without status `1`.
  It has the same queue and `message_id` as the first, so you can recognise it. Its
  bytes are the same too, unless the shovel stamped it in a different second:
  `x-shovelled-timestamp` then differs. Nothing is skipped.

Give every message a message id at the publisher (Kyubi's own RabbitMQ destination
does), so repeats stay recognisable. The check with two real brokers and a shovel
between them, whose link is cut once while messages flow (needs Docker):

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case rabbitmq-in-shovel
```

```powershell
& $python tools/build_setup.py --docker -- python tools/smoke/run.py --no-build --case rabbitmq-in-shovel
```

Expect `PASS rabbitmq-in-shovel/short` and `PASS rabbitmq-in-shovel/deep`. Each cut is
described in `shovel-evidence.json` in the run's evidence folder.

## When something goes wrong

- A queue that does not exist is refused when the connection opens, with
  `source configuration error`. Create the queue on the broker first; check the queue
  name and the virtual host.
- A broker older than 3.8.0 is refused with a message naming the announced version
  and the minimum.
- A wrong password is refused as an authentication failure; the password itself never
  appears in messages. Anonymous login needs a broker that offers `ANONYMOUS`.
- An unreachable broker or a dropped connection shows the source link as down; one
  disconnected gap is recorded per channel, `still down` notes repeat, and reading
  resumes when the broker answers, starting with the unacknowledged messages again
  (status `1`).
- If someone deletes a queue while it is read, RabbitMQ cancels the reader: a gap is
  recorded and the source stops with `source configuration error` until it is fixed.
- A gap with cause `encode failure` means a message body larger than 64 KiB (with
  `record`, a JSON object larger than 64 KiB).
- With `record`, a channel whose encoding is not `json` is refused with
  `source configuration error`.
- `FAIL ...; evidence ...` from the smoke run names the retained logs to inspect.
