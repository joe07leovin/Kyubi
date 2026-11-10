# ADR 0041 — Scale, overload and failover for ingress and egress

Status: Accepted as direction, 2026-11-10 (owner asked about balancers, rate limiting,
fallback paths and egress load balancing). Numbers live in WANT.md "Targets".

## Ingress: no load balancer

Kyubi is the client: it connects to PLCs, not the other way round. A load balancer in
front would have nothing to balance. Scale comes from **assignment**:

1. **Sources are assigned to runtimes.** A plant can run several Kyubi runtimes; each
   source (PLC, historian, system) belongs to exactly one, set in signed configuration.
   Adding a runtime and moving sources to it is how a busy plant scales.
2. **Inside a runtime**, each connection has its own session and bounded queue
   (ADR 0040 / task 003). One slow PLC cannot slow another.
3. **The WAL writes in batches**: many readings per disk sync, never one sync per value.

## Rate limiting protects the PLC, never drops data

Two different things, often confused:

- **Read budgets** (already per adapter, `read_limits`): how hard Kyubi may poll a
  device so it does not overload the PLC. This limits requests, not data kept.
- **What is recorded** is decided in signed configuration (sampling interval,
  deadband — 0 means every change). It is an explicit, reviewable choice.

If readings arrive faster than they can be sealed, the bounded queue applies
backpressure to the adapter. If data is still lost (for example a PLC-side buffer
overflows), Kyubi seals an `Overflow` gap. Nothing is ever dropped silently (WANT.md).

## When the PLC path breaks: gaps, then recovery — not fallback pipelines

1. The adapter session fails → the engine seals a `Disconnected` gap and restarts that
   one connection with backoff. Other sources keep running.
2. **Backfill source per channel** (optional, declared in config): a historian or the
   PLC's own buffer, through the adapter's `History` capability. When the gap closes,
   Kyubi reads the missing span and seals it with a gap-recovery record.
3. **Redundant network path or redundant PLC** (e.g. two endpoints): the adapter
   declares alternate endpoints and fails over itself; the engine only sees one source.
4. **Runtime failure** (the plant computer dies): a standby runtime takes over the
   sources by lease, with a fenced handover so two runtimes never seal the same source
   at once. The switchover window is a gap, recovered from history. Designed with item 5.

## Egress: partition by destination, order per topic

1. **Every destination has its own log position** (like a Kafka consumer offset). A
   slow or down destination falls behind alone; others are not affected. The WAL keeps
   data until every required destination (or the archive) has confirmed it.
2. **Parallel across destinations, ordered within a topic.** Kokonoe sends to different
   destinations in parallel; within one destination it may split work by topic/asset,
   but values for one topic always go out in log order.
3. **Broker-side balancing is the broker's job.** Clustered MQTT brokers spread load
   and consumers can use shared subscriptions. Kokonoe does not imitate a broker.
4. **Cloud egress scales out** from the verified replica: several Kokonoe workers,
   each owning a set of destinations or sites, each with its own position (item 5).
5. **Catch-up after a link drop** is rate-limited per destination so a backlog cannot
   overwhelm the receiving system, while new data keeps flowing in order behind it.

## Not decided here

Lease/fencing mechanism for standby runtimes, exact batch sizes, and per-destination
catch-up limits are decided in their tasks, measured against WANT.md Targets.
