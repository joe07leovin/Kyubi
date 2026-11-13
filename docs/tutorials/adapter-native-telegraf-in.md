# Bring Telegraf measurements into Kyubi

This source is like a receiving desk for an existing courier: Telegraf keeps
collecting equipment, and Kyubi accepts its HTTP line-protocol deliveries.

## Try it

Open Windows PowerShell in the checkout with Python 3.11+ and the pinned Rust
prerequisites installed. For the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-telegraf-in
& $python crates/kyubi-push-source/tests/probe.py native-telegraf-in
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-telegraf-in
```

Use your installed Python path if different. The first probe owns a listener and
HTTP clients, exercises both write paths, then prints:

```text
PASS: bounded/authenticated HTTP, partial refusal, next-Read confirmation, exact crash replay and drain
```

The normal installed smoke expects `PASS native-telegraf-in/short` and
`PASS native-telegraf-in/deep` on supported WAL storage. It supplies its own local
fixture settings; no token variables need exporting. With Docker available,
exercise the pinned real Telegraf output too:

```powershell
& $python connectors/native-telegraf-in/probe_telegraf.py connectors/native-telegraf-in/smoke.toml
& $python tools/build_setup.py --docker -- python tools/smoke/run.py --case native-telegraf-in-server
```

The native real-output probe prints `PASS: pinned Telegraf output posts real gzip HTTP; measurement, tags, field and source time survive`.

## Change one existing Telegraf output block

Review/install the package through the [starter guide](../adapter-starter-kit.md),
then create its source through Setup: `listen=127.0.0.1:8096`,
`token=env:KYUBI_PUSH_TOKEN`, `unauthenticated_loopback=false`. Supply that same
secret through the Kyubi and Telegraf services' secret environments. Declare the
measurement, complete tag set and field for each point, for example:

```json
[{"measurement":"cpu","tags":{"host":"fixture"},"field":"temperature"}]
```

Browse shows the exact point name `["cpu",{"host":"fixture"},"temperature"]`. In your existing Telegraf
configuration, replace one output block with:

```toml
[[outputs.influxdb_v2]]
  urls = ["http://127.0.0.1:8096"]
  organization = "kyubi"
  bucket = "raw"
  token = "${KYUBI_PUSH_TOKEN}"
  content_encoding = "gzip"
  timeout = "10s"
```

Run the reviewed Kyubi source before sending. For another machine, point the URL
at your trusted TLS reverse proxy and configure the matching listener upstream.
The organisation/bucket are retained routing labels. `/api/v2/write` is supported;
the v1 output also works at `/write` with `skip_database_creation=true` and a
`Token` Authorization header in its `http_headers`. This receiver implements the
write paths, so it does not create or query an Influx database. Format/path and
output-option references are in the [connector README](../../connectors/native-telegraf-in/README.md).

## Telegraf can also read Kyubi's MQTT output directly

With an existing Kyubi JSON MQTT destination publishing a numeric temperature at
`kokonoe/_unmapped/plc/temperature/state`, add this Telegraf input block using the
same broker. No additional Kyubi adapter is required:

```toml
[[inputs.mqtt_consumer]]
  servers = ["tcp://127.0.0.1:1883"]
  topics = ["kokonoe/_unmapped/plc/temperature/state"]
  client_id = "telegraf-kyubi-temperature"
  qos = 1
  topic_tag = "topic"
  data_format = "json_v2"
  [[inputs.mqtt_consumer.json_v2]]
    measurement_name = "kyubi_temperature"
    timestamp_path = "sourceTime"
    timestamp_format = "2006-01-02T15:04:05.000Z"
    [[inputs.mqtt_consumer.json_v2.field]]
      path = "value"
      type = "float"
    [[inputs.mqtt_consumer.json_v2.tag]]
      path = "quality"
```

Use the actual state topic and the broker's TLS/auth settings for your deployment.
This example consumes the existing JSON `value`, `quality` and `sourceTime`;
For the JSON record produced by this HTTP source, select `value.value` to extract its nested numeric value. This block describes the JSON MQTT destination.

## When input is refused

401 means the service token is missing/wrong. 400 gives line numbers and fixed
causes; valid siblings are kept and handed to the host first. An unselected
field is refused explicitly. 413 means an input budget was exceeded; 503 means
capacity or host handoff was not confirmed. Retain and retry unconfirmed input.
Keep exact request bytes for recognisable repeats. A supported source timestamp
and value type remain in each reading, including full nanoseconds in the payload.

**May repeat after a crash, never skips** under the agreed next-Read policy.
HTTP success waits for the following host Read after the entire offered batch.
The source contract has no "sealed through" acknowledgement, so this does not
prove WAL sealing or exactly-once delivery. A WAL storage refusal must be fixed
by using supported storage; no guard is bypassed.

After the first delivered batch, silence longer than `expected_interval_ms` reports one loss. The host shows a gap per selected point, still down while quiet, and recovered on the next delivery. The default comes from `policy.toml`. Send-on-change sources can set `expected_interval_ms = "0"`; authenticated `GET /status` then reports `silence_detection: disabled`. No loss is inferred before the first delivery.
