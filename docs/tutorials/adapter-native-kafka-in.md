# Read records from Kafka topics

Kafka consume in reads the records other systems already publish to Kafka (or
Redpanda) topics and keeps each one as a reading. It is like reading a shared
notice board without taking anything down: Kyubi never joins a consumer group,
never commits an offset and never writes to the broker, so other readers see the
board exactly as before.

One channel is one topic, all of its partitions. You declare how the record
value is meant to be read: `bytes` (default), `utf8` or `json`. What is kept:

- the record value, byte for byte; a value that is not valid text or JSON for the
  declared encoding is kept as `bytes` instead of being dropped or changed;
- the record's own time (producer time, or broker append time where the topic
  uses it) as the source time;
- an empty value (a deletion marker, "tombstone") as an empty reading with
  status `1`.

Record keys and headers are **not** kept. Connections are plaintext only (no TLS,
no SASL); use it on an isolated network.

Reading starts at the newest record each time collection starts. After a dropped
connection it continues where it stopped, as long as those records still exist;
the time without a connection is recorded as a gap either way. Records that vanished before they were read
(deleted by retention or compaction) are recorded as an overflow gap on that
topic's channel. Compressed record batches cannot be decoded yet; each one is
recorded as an encode-failure gap on its channel, never silently skipped. Ask
producers for `compression.type=none` on topics you read.

## Try it

The package brings its own loopback broker that publishes a counter to the topic
`counter` every 10 ms. On Linux or macOS, in this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case kafka-in
```

In Windows PowerShell (use your installed Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case kafka-in
```

The build ends with `Built declared smoke artifacts`. The run installs the package
into disposable state, collects from the simulated broker, stops the broker for a
few seconds, restarts it, restarts the collector and verifies the log. Expect:

```text
PASS kafka-in/short
PASS kafka-in/deep
```

`status` and text `read` show the peer as `Kafka broker` with version
`not announced`: Kafka does not announce its release in the requests used here.

The deeper check runs the same steps against a real Redpanda broker in Docker
(it needs Docker; the image is pulled once):

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case kafka-in-redpanda
```

Expect `PASS kafka-in-redpanda/short` and `PASS kafka-in-redpanda/deep`.

## When something goes wrong

- A topic that does not exist is refused when the connection opens, with
  `source configuration error`; Kyubi never creates topics. Check the topic name
  in the channel address (letters, digits, `.`, `_`, `-`).
- `Connection security` other than plaintext is refused: this package has no TLS
  or SASL support.
- An unreachable broker shows the source link as down; one disconnected gap is
  recorded per channel, `still down` notes repeat, and reading resumes when the
  broker answers.
- Gaps with cause `overflow` mean records were deleted before Kyubi read them;
  `encode failure` means a compressed batch, or a value larger than 64 KiB.
- `FAIL ...; evidence ...` from the smoke run names the retained logs to inspect.
