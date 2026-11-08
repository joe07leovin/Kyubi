# ADR 0014: Kyubi Host: log-first, Kafka-style, with an MQTT face

> **Current reading (2026-11-08):** Kokonoe is current name; WAL replay and MQTT projections
> exist under 0018. General consumer-offset service, collector HA and cloud
> retention/replication are not implemented by this proposal.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-10-30
- **Milestones:** M6 (Kyubi Host), M6c (Kyubi Host HA), M3b (committed consumer offsets)

## Context

**Kyubi Host is Kyubi's plant namespace (a unified namespace with history and
proof)**: the live state of every signal, the full history behind it, and
the proof that each value is the one sealed. A common unified namespace is
an MQTT broker holding the latest values: convenient, but a broker keeps
no history, a restart can lose what it held, and nothing says a value is
the one the plant produced. Kyubi already has what such a broker lacks:
a sealed, hash-chained, append-only log per edge (ADR 0003, 0004), with
gaps recorded explicitly (ADR 0007).

Kafka shows how a durable log serves many consumers: partitions, keys,
offsets, consumer positions, replay, retention, replication. Kyubi Host takes
that shape from the log Kyubi already has, sized for an edge and
native to OT, and puts an MQTT face on it for convenience.

## Decision

### The log face (the truth)

| Kafka | Kyubi Host |
|---|---|
| topic partition | **one sealed log per edge** (`<edge>/raw`, ADR 0004) |
| record key | **channel** (`ChannelId`) |
| offset | **record number** (`SeqId`, `RecordRef`) |
| consumer fetch | **pull**, from any record number; **replay** from the first |
| committed consumer offsets | **committed consumer positions**, kept by Kyubi per consumer (M3b) |
| retention | segments deleted only once **acknowledged** downstream (M7, ADR 0004) |
| replication | **import** of an edge's sealed log into the cloud (M7, ADR 0004) |
| idempotent producer | sealing by Kyubi alone; re-sends recognised (`source_id`, ADR 0005) |
| delivery | **at-least-once**; consumers deduplicate by record number |

- Consumers read the sealed log, never an intermediate copy. Whatever they
  were shown is in the log, verified by its chain.
- A consumer keeps its position as a committed record number; after a
  crash it resumes from there and drops anything at or below what it
  already processed.

### The MQTT face (the convenience)

- **Mosquitto** brokers (ADR 0006), **Sparkplug B** (KairOS consumes
  it) and JSON beside it, so plain MQTT tools show readable values. Topics from the ISA-95/88 mapping (M3a, ADR 0009); raw
  channel names, marked unmapped, until a channel is mapped.
- **Retained latest values are a compacted view**, rebuilt from the log:
  per channel, the latest sealed value (or its gap), like a compacted
  topic. On (re)connecting to a broker, Kyubi republishes the view from
  the log.
- **Brokers are disposable.** A broker holds nothing that is not in the
  log: lose one, start another, and the view is rebuilt. Kyubi keeps a
  failover list of brokers (M6); M6c runs two and proves consumers recover
  through the log face when one is killed.
- Nothing flows from the MQTT face back into Kyubi or the plant (ADR
  0006, 0012).

### Beyond Kafka

- **Proof:** every value leads back to a sealed record, and the hash chain
  shows nothing was changed or removed (ADR 0002, 0003).
- **Explicit gaps:** missing data is a record (`DataGap`, with a cause and
  a span), not an absence a consumer must guess at.
- **OT-native:** channels, units, ISA-95/88 context, source quality and
  native status codes travel with each value.
- **Edge-sized:** one process and a file per log on a small box; no
  cluster, no ZooKeeper or controller quorum.
- **Kafka itself** is at most a future, optional **Sink** (ADR 0011), for
  sites that already run it; Kyubi Host never depends on it.

## Consequences

- Kyubi Host's history and proof come from the log Kyubi already keeps; the
  MQTT face is a projection of it and can always be rebuilt.
- M6 comes first, then a minimal M3b HTTP API; committed consumer
  positions follow later. M6 adds the
  compacted view, republishing on reconnect and a broker failover list;
  M6c proves broker failure is harmless.
- Consumers must deduplicate by record number (at-least-once).
- High availability of Kyubi itself (two instances, two chains) is a
  later milestone; until then an edge has one writer.

## Alternatives considered

- **A broker as the namespace** (retained messages as the store): no
  history, no proof, and a broker failure loses state.
- **Kafka as the core:** history and offsets, but a cluster to run at each
  edge, no hash chain, no explicit gaps, and not OT-native. Kept as an
  optional Sink.

## Open questions

1. Where committed consumer positions live (in Kyubi's own small store,
   or as records in a derived log).
2. How long the compacted view keeps a channel that was removed from the
   configuration.
