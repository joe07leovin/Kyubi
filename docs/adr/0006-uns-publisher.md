# ADR 0006: Kyubi Host publisher (the MQTT face)

> **Current reading (2026-11-08):** Kokonoe is the current product name. MQTT JSON and Sparkplug
> B exist; 0018 refines early payload/topic/broker proposals. Named downstream applications and
> live/validated cloud branches are historical/planned context, not runtime dependencies.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-10-29
- **Milestone:** M6
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

The plant needs a unified namespace: one place, organised by the
ISA-95 equipment hierarchy, where any system finds the current value of any
signal. Kyubi already holds every reading, sealed and verified. It is the
natural builder of the plant-data part of it, provided that publishing
keeps its guarantees: every published value is traceable to a sealed record,
nothing is skipped, and nothing flows back from Kyubi Host into Kyubi or the
plant.

That namespace is **Kyubi Host, Kyubi's plant namespace (a unified namespace
with history and proof)**: the live state, the full history behind it,
and the proof that each value is the one sealed. How it is built is ADR
0014; this ADR is its MQTT face.

## Decision

Kyubi publishes plant data to an **external MQTT broker**.

### Broker

- **Eclipse Mosquitto or HiveMQ Community Edition**, run as a separate
  container. Kyubi is a client of it and does not embed a broker.
- **Not EMQX 5.9 or later**, because of its licence.
- MQTT 5 where the broker supports it, 3.1.1 otherwise; TLS and a dedicated
  Kyubi account.

### Order (planned 2026-10-30)

- **Sparkplug B and JSON together** (changed 2026-11-01): KairOS consumes
  Sparkplug B; the JSON message below is published beside it, so
  `mosquitto_sub` and MQTT Explorer show readable values.
- **Topics from the M3a mapping** (the ISA-95/88 mapping file and CSV,
  ADR 0009). Until a channel is mapped, its **raw channel name** is used
  as a stopgap (device and address, made topic-safe), and the message
  says it is unmapped, so that nothing waits for the mapping.
- Milestone M6 follows M3a and M2c, and comes before Ontology rules and
  the minimal M3b HTTP API (README §10).

### Topics

- Topics come from the **ISA-95 mapping** configured per channel:
  `enterprise/site/area/unit/equipment/signal`, for example
  `gis/pbg/salts/u200/tk-201/level`.
- Every segment is lowercase `[a-z0-9-]`; wildcards (`+`, `#`) and `$`
  prefixes are rejected when the configuration is loaded. Every channel maps
  to exactly one topic, and no two channels map to the same topic.

### Messages

JSON first, Sparkplug B later. One message per record:

```json
{
  "v": 1,
  "value": 12.5,
  "time": "2026-10-29T12:00:00.123Z",
  "quality": "good",
  "record": "pbg-salts-edge01/raw#1234"
}
```

- `value` is decoded from the payload using the channel's `PayloadEncoding`.
  A value JSON cannot represent (NaN, infinity) is published as `null` with
  quality `bad`.
- `time` is the device's timestamp when present, otherwise the time Kyubi
  received the reading.
- `quality` is `good`, `uncertain` or `bad`: the class the source reported
  (`source_quality`, ADR 0002 amendment 2) when present, otherwise `good` for
  a value that decodes and `bad` for one that does not. When the source gave
  a native code, it is published too, as `status`, for example an OPC UA
  `StatusCode` as is.
- `record` is the `RecordRef`, so **every Kyubi Host value traces back to the sealed
  record**, and from there through the hash chain. Ids increase per log, so a
  consumer can also discard duplicates and out-of-order values with it.

### Retained values and branches

- Every message is published **retained**, at QoS 1, so a new subscriber
  immediately gets the last value of each topic.
- Optional **live** and **validated** branches: live values as soon as they
  are sealed; validated values once checks have run. Each is enabled per
  deployment.

### Only acknowledged data

The publisher publishes records only up to the head recorded in `ACKED`, and
never writes `ACKED` itself (ADR 0003, "Serving outside the WAL"). A value
in Kyubi Host can therefore never be lost by a WAL recovery. It may trail the
durable head by the `ACKED` window (at most 10 batches or 1 s by default).

### Resuming without gaps

- The publisher reads records in id order and keeps a **persisted log
  position**: the highest id such that it and every earlier record have been
  acknowledged by the broker (`PUBACK`).
- The position is stored outside the log and advanced only over that
  contiguous acknowledged prefix, like the WAL's acknowledged head (ADR 0003).
- After a restart, publishing resumes from the persisted position. **No gaps;
  duplicates only within at-least-once**, which consumers can discard by
  `record`. The last value of each topic, and so its retained message, ends
  up correct.

### Who writes what

- **Kyubi is the only writer to the plant-data branch**, enforced by broker
  ACLs, not just by convention.
- **Kyubi never accepts commands from Kyubi Host.** The publisher does not
  subscribe to anything, and nothing received over MQTT reaches the log, a
  connector or a device.
- Other systems may publish their own branches. When Kyubi needs that data,
  it comes in through the front door (ADR 0005), as a sidecar that subscribes
  to that branch and posts readings to `/ingest`. It is then sealed like any
  other reading.

### Architecture

Kyubi Host is **another output reading from the log**, like the API.
It reads through the existing `LogReplay` / `RowReader` ports and uses the
head to know when there is more to publish. **No port changes are needed.**
The MQTT client is an adapter (`rumqttc` is the candidate: pure Rust,
Apache-2.0), and `kyubi-bin` wires it in. The ISA-95 mapping is
configuration.

## Consequences

- The plant gets a namespace whose values are each provably backed by a sealed
  record.
- Systems that only speak MQTT can consume Kyubi data without the API.
- One more process to run and secure (the broker), and broker ACLs become part
  of Kyubi's security posture.
- At-least-once delivery means consumers must tolerate duplicates; the
  `record` field makes that easy.

## Alternatives considered

- **Embedding a broker in Kyubi.** One less container, but couples Kyubi Host's
  availability to Kyubi's and makes Kyubi a general-purpose message hub.
- **EMQX.** Capable, but its licence from 5.9 does not fit.
- **Sparkplug B only.** More structure and birth and death certificates, but
  harder to inspect and adopt; JSON beside it lowers the barrier (2026-11-01).
- **Publishing from the connectors, before the log.** Faster, but values
  would not be sealed yet and could not carry a `RecordRef`, which breaks
  traceability and "store first".

## Open questions

1. **Where the publisher runs.** The live branch can be published by the edge
   from its raw log to an on-site broker, and keeps working when the cloud
   link is down. The validated branch needs check results, which are in the
   cloud's derived log (ADR 0004). Proposal: live from the edge; validated
   from the cloud to a cloud broker, or bridged to the site broker.
2. **Where quality comes from.** *Resolved.* Each reading stores the
   quality its source reported (`source_quality`: a class and the native
   code), sealed with it (ADR 0002, amendment 2, made before any real data).
3. **Corrections and gaps in retained values.** When a record is
   tombstoned, or a `DataGap` is recorded, should the retained value be
   replaced (for example with `null` and quality `bad`)? Proposal: yes, with
   the tombstone's or gap's own `RecordRef`.
4. **Changing a channel's topic.** The old topic keeps a stale retained
   value. Proposal: on a mapping change, the publisher clears the old topic's
   retained message (an empty retained publish) and logs it.
