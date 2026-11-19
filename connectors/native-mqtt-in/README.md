# MQTT and Sparkplug B subscribe (read only)

A read-only source package (crate and binary `native-mqtt-in`) on the shared MQTT
library `kyubi-mqtt`: the same connection, TLS, credential and Sparkplug protobuf
code, topic and datatype tables as the MQTT output, reading instead of publishing. A source holds readings until Kyubi has sealed
them; the output waits for the broker's acknowledgement. Built on the shared
translation core (`kyubi-clr`) and the shared sealed-through handoff
(`kyubi-push-source`); MQTT by rumqttc, protobuf by prost, line protocol by
influxdb-line-protocol. No vendor SDK code.

## One model, many wire languages

Every message is translated into Kyubi's one model (channel, value, time, quality,
unit, source-authored names). The wire language is a file in `languages/`, chosen
by the `language` setting:

| File | Language | How |
|---|---|---|
| `sparkplug-b.json` | Sparkplug B 3.0 | decoder module + host state; the file names quality, unit, range and documentation properties and how partly compliant nodes behave |
| `topic-value.json` | one value per topic (`plant/line1/pump3/speed` -> `1480`) | profile file |
| `uns-json.json` | ISA-95 / UNS JSON `{"value","timestamp","quality"}` | profile file |
| `iot-gateway-json.json` | IoT gateway JSON `{"timestamp","values":[{"id","v","q","t"}]}` | profile file |
| `opcua-pubsub-json.json` | OPC UA PubSub over MQTT, JSON encoding (Part 14), DataValue fields | profile file |
| `influx-line.json` | line protocol over MQTT | decoder module (a grammar no layout can state) |

A new JSON or text shape is a new profile file supplied as reviewed package data
(`languages/<name>.json`); no rebuild. The same files encode in the other direction
(`capability: both`).

## Read only

Nothing is published: no NCMD, DCMD, rebirth request or STATE. The subscription
filters are the `topics` setting; `#` and `$SYS` are refused, and a Sparkplug
source subscribes under `spBv1.0/` only. QoS 1 deliveries are acknowledged only
after Kyubi reported the readings they produced sealed; until then the broker keeps
them, and when the package's handoff is full the reader stops reading the broker
(the far side slows down; nothing is dropped). Each connection uses the
`client_id_prefix` plus a random part.

TLS is required for any broker not on loopback; plain text needs
`allow_plain_text` and a written `plain_text_reason`. Credentials are references
(`env:NAME`) resolved by the host. A user name carrying a virtual host is
`virtual_host` + `:` + user.

## Sparkplug B host behaviour

- Births teach metrics, aliases, datatypes, units, ranges, documentation and
  templates. Each metric is a channel `group/node[/device]/metric`; a template
  instance member is `.../instance/member` with the template name as kind hint.
- Data is read by alias; `seq` is checked per edge node.
- Metric names may hold `/` (the specification's own `Node Control/Rebirth` does):
  the shipped file says `"metric_slash":"keep"`. A site that wants `/` refused
  supplies its own `sparkplug-b.json` with `"metric_slash":"refuse"`. `+` and `#`
  are always refused and counted.
- A sequence gap, NDEATH, DDEATH or a lost broker connection is a declared gap for
  the channels it covers. With `store_and_forward: false` its reason is
  `source_keeps_no_history`; nothing is waited on as backfill.
- Data that names its metrics with no birth seen is read and marked `no_birth_seen`
  (status bit 1, quality at most uncertain); a later birth fills the metadata in.
- Alias-only data waits for its birth, at most `held_without_birth` messages per
  node; past that the oldest is declared lost (`alias_without_birth`).
- `is_historical` values carry status bit 2 (`historical`).
- Every departure from the specification is counted per node (data before birth,
  sequence missing, reset or jumped, unsupported datatype, stale death, a template
  reference that matches its definition only by folder suffix).

## Field broker behaviour

| Seen in the field | What the source does |
|---|---|
| virtual-host user names | `virtual_host` setting |
| QoS 2 or 1 downgraded | reading goes on; status `qos_downgraded` |
| retained messages limited or unwanted | `accept_retained` (skipped ones are counted) |
| subscription refused with a failure code | session ends with a configuration issue; status `subscription_refused` |
| subscription refused by closing the connection | the same, status `subscription_closed` |
| nothing arrives | after `empty_subscription_ms` status names the filters; one silence loss |
| a packet over `max_packet_bytes` | refused and counted (`oversized_packet`); reconnect |

The package prints one `mqtt source status {json}` line on stderr when its counts
change (at most every `status_ms`): messages, readings, unselected values, refused
messages by cause, gaps by reason, departures per node, connection outcomes.

## Real plant tools

```text
native-mqtt-in record --host H --port P [--ca CA.pem] --user-env VAR --password-env VAR
                      --topic spBv1.0/# --out FILE --max-bytes N --max-seconds S
native-mqtt-in shape  --recording FILE --seed N --out PLAN.json
native-mqtt-in replay --recording FILE --broker 127.0.0.1:PORT [--speed max|1|N]
native-mqtt-in plant  --plan PLAN.json --broker 127.0.0.1:PORT [--speed max|N]
native-mqtt-in broker --listen 127.0.0.1:PORT
```

`record` is read only, acknowledges each message after its line is written, hashes
each message into a chain and seals the file; it refuses a folder inside a
repository and an existing file. `shape` keeps counts (groups, nodes, devices,
metrics, datatypes, templates, births, deaths, sequence gaps, rates) and replaces
every name; no value is kept. `replay` and `plant` publish to a loopback broker only.
Their bounds, client id prefixes and the simulator's topic and period are the
`[tools]` section of `policy.toml`.

## Measured (debug build, Windows laptop, loopback broker)

- Sustained: about 630 messages and 6,300 metrics per second with ten metrics per
  DDATA, QoS 1 held until sealed, one host cycle in process
  (`sustained_rate_is_measured_without_loss_doubling_or_reordering`).
- A birth of 10,000 metrics (299 kB): learned in about 0.22 s; a 10,000-metric
  DDATA by alias in about 0.09 s.
- Translation per message (shared proof) is below the measured adapter step for
  every language.

These are measurements, not targets; the tests fail only on loss, doubling,
reordering, or a bound passed.
