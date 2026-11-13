# Read records from Kafka topics

Kafka consume in reads the records other systems already publish to Kafka (or
Redpanda) topics and keeps each one as a reading. It is like reading a shared
notice board without taking anything down: Kyubi never joins a consumer group,
never commits an offset and never writes to the broker, so other readers see the
board exactly as before.

One channel is one topic, all of its partitions. Two connection settings decide
what you get:

- `payload`: `record` (default) keeps each record as one JSON object, so the
  channel's encoding is `json`:

  ```text
  {"topic":"counter","partition":0,"offset":41,"timestamp_ms":1763030400123,"key":"Y291bnRlcg==","value":"NDI=","headers":[["unit","YmFy"]]}
  ```

  Key, value and header values are base64 (`null` when absent); the fields are
  always in this order, so the same record always gives the same bytes. Most
  producers put the identity of a thing (a pump, an order) in the key, so keep
  this mode unless you only need the values. `value` keeps only the value, byte
  for byte, declared as `bytes`, `utf8` or `json`; a value that does not fit is
  kept as `bytes`. Keys and headers are not kept in `value` mode.
- `start`: where a partition starts the very first time, when Kyubi has no read
  position for it yet: `earliest` (default, every record the topic still keeps)
  or `latest` (only new records).

The record's own time (producer time, or broker append time where the topic uses
it) is the source time. A deletion marker ("tombstone") has an empty value and
status `1`. Connections are plaintext only (no TLS, no SASL); use it on an
isolated network.

**It may repeat after a crash, it never skips.** Kyubi keeps its own read
position for every partition (like a bookmark on that notice board) and moves it
only after the records before it were handed over. After a stop, a crash or a
lost connection, reading continues from the bookmark, so records published while
Kyubi was stopped are still read, and a few records may be read twice. A repeat
is easy to spot: same topic, partition and offset, same bytes. Records deleted by
retention or compaction before they were read are recorded as an overflow gap on
that topic's channel, and reading continues at the oldest record still kept.
Compressed record batches cannot be decoded yet; each one is recorded as an
encode-failure gap on its channel, never silently skipped. Ask producers for
`compression.type=none` on topics you read.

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
- A channel whose encoding is not `json` is refused with the default `record`
  payload; declare `json`, or set `payload` to `value`.
- Gaps with cause `overflow` mean records were deleted before Kyubi read them;
  `encode failure` means a compressed batch, or a reading larger than 64 KiB.
- The same offsets twice after a restart are expected repeats, not new records.
- `FAIL ...; evidence ...` from the smoke run names the retained logs to inspect.
