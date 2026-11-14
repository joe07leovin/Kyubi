# Collect what devices already publish over MQTT

This source listens to an MQTT broker the way a radio listens to a station: it
picks the topics you choose and keeps every message it hears, with its exact
bytes. One channel is one exact topic. It only listens: it subscribes at QoS 0,
publishes nothing and acknowledges nothing to the broker. While the connection
is down, the broker does not keep messages for it, so Kyubi records that time as
a loss (a gap) instead of pretending nothing happened.

The connection is plain MQTT 3.1.1 without TLS. A user name and password can be
given as references such as `env:MQTT_USER`; the values are never written into
settings.

## Try it

The package brings its own loopback broker and a publisher that sends a counter
on two topics every 10 ms, so you need no broker for this check. On Linux or
macOS, from this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case mqtt-in
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case mqtt-in
```

In Windows PowerShell, with your Python 3.11+ executable:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case mqtt-in
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case mqtt-in
```

The build ends with `Built declared smoke artifacts`. The second command starts
the broker, installs the package into disposable state, collects both topics,
stops the broker for a few seconds and starts it again, restarts the collector
and checks the log. Expect:

```text
PASS mqtt-in/short
PASS mqtt-in/deep
```

`status` and `read` show the version label `MQTT` as `not announced`: MQTT
brokers do not say which release they run.

For the deeper check against a real Mosquitto broker (`eclipse-mosquitto:2.0.22`),
Docker must be running:

```text
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --build-only --case mqtt-in-mosquitto
python3 tools/build_setup.py --docker -- python3 tools/smoke/run.py --no-build --case mqtt-in-mosquitto
```

Expect `PASS mqtt-in-mosquitto/short` and `PASS mqtt-in-mosquitto/deep`.

## Settings and channels

- **Broker host** and **Broker port** (usually 1883).
- **Client identifier**: unique on that broker; another client with the same
  identifier takes the session over and this one sees a lost connection.
- **User name reference** and **Password reference**: optional, set both or none.
- **Discovery filter**: the topic filter watched for one second when you browse
  for topics (default `#`, everything).
- A channel is an exact topic, without `+` or `#`, with encoding `bytes`, `utf8`
  or `json`. A message that is not valid text or JSON for its channel is still
  kept, marked with encoding `bytes`. A message the broker replays because it was
  retained is marked with status `1`. MQTT 3.1.1 carries no message time, so
  only Kyubi's receive time is recorded.

## When something goes wrong

- The broker cannot be reached or drops the connection: the source shows as
  down, every selected topic gets one `disconnected` gap, and Kyubi reconnects
  every second. Messages published meanwhile are not delivered by the broker.
- Wrong user name or password: the source stops as failed with an
  authentication error instead of retrying.
- A topic with `+` or `#`, or another encoding, is refused when the connection
  is reviewed.

## Restart around a sealing receipt

Run `cargo test --locked -p native-mqtt-in --test conformance sealed_through_shared_replay -- --exact`
with the explicit fixture Python environment set as above. It uses the actual
installed package and the unchanged shared replay exercise. An unsealed pending
batch repeats after the process is killed; a batch witnessed by WAL replay does
not. Only the receipt advances the private confirmed sequence. QoS 0 still cannot
recover publications while disconnected; that interval is reported as loss.
The focused test isolates receipt ordering with an in-memory log; run the full
shared suite on trusted local/block storage for WAL crash durability.
