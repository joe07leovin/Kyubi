# Collect Sparkplug B metrics from edge nodes

This source reads Sparkplug B, the MQTT convention many edge gateways use. It is
like reading a register where every page is numbered: each edge node announces
itself with a birth certificate that names its metrics, then sends numbered
updates. Kyubi keeps every metric value with its own time, notices a missing
page number and records it as a loss for that node's channels, and records a
death certificate (the node went offline) as a lost connection.

It is a listening host application only. It never publishes, never asks a node
to rebirth, never sends commands and acknowledges nothing to the broker. The
connection is plain MQTT 3.1.1 without TLS; a user name and password can be
given as references such as `env:MQTT_USER`.

A channel is one metric, written `group/edge node/device/metric`. For a metric
of the edge node itself the device part is empty: `plant/edge1//Temperature`.

## Try it

The package brings its own loopback broker and a fixture edge node `edge1` in
group `plant` with one device `dev1`. On Linux or macOS, from this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case sparkplug-in
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case sparkplug-in
```

In Windows PowerShell, with your Python 3.11+ executable:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case sparkplug-in
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case sparkplug-in
```

The build ends with `Built declared smoke artifacts`. The second command collects
`plant/edge1//Counter`, `plant/edge1//Temperature` and `plant/edge1/dev1/Level`,
takes the broker away and back, restarts the collector and checks the log. Expect:

```text
PASS sparkplug-in/short
PASS sparkplug-in/deep
```

`status` shows the labels `MQTT` and `Sparkplug B` as `not announced`: neither
protocol says which release the other side runs.

For the deeper check against a real Mosquitto broker (`eclipse-mosquitto:2.0.22`),
Docker must be running:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --build-only --case sparkplug-in-mosquitto
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case sparkplug-in-mosquitto
```

Expect `PASS sparkplug-in-mosquitto/short` and `PASS sparkplug-in-mosquitto/deep`.

## What is kept

- Each metric value in the encoding of its Sparkplug type (for example Double as
  `f64be`, String as `utf8`, DateTime as milliseconds in `u64be`). If a node
  changes a metric's type, the value is kept with its new encoding.
- The metric's own timestamp, else the message's.
- A `Quality` property, when present, as the status, and as good, uncertain or
  bad by its OPC quality bits. An explicit null is kept as an empty, bad value.
- Data sets, templates and arrays are not single values: each one is recorded
  as a gap of cause `encode failure` on its channel.

## When something goes wrong

- A missing sequence number: an `overflow` gap on every selected channel of that
  edge node; the values after it are still kept.
- Updates that use aliases from a birth Kyubi did not see (for example after it
  started late): they cannot be named, so they are recorded as an `overflow` gap
  for that node until its next birth. Ask the node's owner to rebirth it; this
  package does not send rebirth requests.
- A node or device death certificate: a `disconnected` loss. Kyubi currently
  records it for every selected channel of the connection, not only that node.
- Browsing lists only metrics from births seen during its one-second window.
- The broker cannot be reached: the source shows as down and reconnects every
  second; wrong credentials stop it as failed.
