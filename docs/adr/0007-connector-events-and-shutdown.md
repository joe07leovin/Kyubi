# ADR 0007: Connector events and shutdown

> **Current reading (2026-11-08):** Implemented as Source/SourceEvent (0011), with drain/gap
> semantics. 0013/0016 refine shutdown and terminal failures; current business receipt admission
> is a separate port, not an implemented generic telemetry sidecar ack variant.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-10-29
- **Milestone:** M2 (changes the `Connector` port of ADR 0001)
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

The `Connector` port streams `Result<RawReading, ConnectorError>`. That is
not enough for M2:

- **A connector is the first to know that data is missing.** When an OPC UA
  session drops, or a queue overflows, the connector knows which channels
  are affected and since when. "Silence is explicit" requires a `DataGap`
  in the edge's raw log, sealed next to the readings. The port has no way to
  hand one over.
- **The stream ends "when the session ends".** With reconnects handled
  inside the connector, a lost session is a gap, not the end of the stream.
  The port should say which failures end the stream.
- **Shutdown must not lose readings silently.** A connector keeps a small
  bounded queue between the protocol library and the stream. If the
  composition root drops the stream and then closes the connector, anything
  still queued is lost without a trace. The `close()` first proposed in the
  M2 plan, called after the stream is dropped, has exactly that flaw.
- **The front door (ADR 0005, open question 2) will later need an
  acknowledgement per reading.** Whatever we add now should leave room for
  it.

## Decision

### Owner amendment: gap coverage is ordered, not timed

A gap means **possible loss between the last sealed reading and the next sealed
reading of each channel it names, by order**. It does not invalidate those readings.
Until the next reading arrives, that side remains open. `last_seen` and `detected_at`
remain unchanged clock metadata, not bounds on which values might be missing.
There is no clock widening and no record-layout or hash-encoding change.

An independent sent witness correlates the neighbouring sealed values with their
positions in that channel's send order. Missing sends strictly after the preceding
value and before the following value are declared loss; absence outside a gap stays
unexplained. Timestamps and numeric comparison of values do not decide membership.
This accounts for a value sent earlier but still unsealed when the process stops.
It does not recover that value after a restart.

### Events

`run` yields events, not only readings:

```rust
/// What a connector hands over.
pub enum ConnectorEvent {
    /// A reading as received.
    Reading(RawReading),
    /// Possible loss between neighbouring sealed readings of a channel, by order.
    Gap(DataGap),
}

/// Possible loss in one channel's reading sequence (also `Record::DataGap`).
pub struct DataGap {
    pub channel: ChannelId,
    pub cause: GapCause,
    pub last_seen: TimestampMs,
    pub detected_at: TimestampMs,
}

/// Why a gap exists. Codes are part of the hash encoding (ADR 0002, amendment 3).
pub enum GapCause {
    /// The connection to the source was lost or could not be made.
    Disconnected = 1,
    /// Connected, but nothing arrived when something should have.
    Silence = 2,
    /// Values were discarded, by our bounded queue or by the source's own.
    Overflow = 3,
    /// Kyubi itself was not running (or not reading this channel).
    Downtime = 4,
    /// A value arrived but could not be re-encoded for storage (ADR 0008).
    EncodeFailure = 5,
}
```

- **`DataGap` becomes a struct**, used both by `ConnectorEvent::Gap` and by
  `Record::DataGap(DataGap)`, so there is one definition. The pipeline turns
  each event into a record: `Reading` into `Record::RawPayload`, `Gap` into
  `Record::DataGap`. A connector can never produce a `CheckResult` or a
  `Tombstone`, which yielding `Record` directly would have allowed.
- **`last_seen`** is the receive time of the last reading of that channel.
  If none was received in this run, it is the time the connector started
  waiting for the channel.

### Run and shutdown

```rust
/// A boxed, sendable future, as taken by the ports.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

fn run(&mut self, shutdown: BoxFuture<'static, ()>)
    -> BoxStream<'_, Result<ConnectorEvent, ConnectorError>>;
```

- **Shutdown is a future passed to `run`**, not a separate `close()`. When
  it completes, the connector stops accepting new data from the source,
  closes the session cleanly (OPC UA: `CloseSession`, deleting its
  subscriptions), yields every event it has already received, and then ends
  the stream. Nothing received is dropped. The composition root passes
  something like `token.cancelled_owned()`; core stays runtime-neutral
  because the type is a plain `std` future.
- **`close()` is not added.** It is replaced by the shutdown future, for the
  reason in the context: a `close()` that runs after the stream is dropped
  cannot hand over what is still queued.
- **The stream does not end on a lost connection.** Transient failures
  (connection lost, reconnect failed, server restarting) become `Gap`
  events while the connector reconnects on its own.
- **`Err` items are for failures that need a human**, such as a server
  certificate that is not trusted, or a configured node that does not exist.
  An `Err` is yielded for each such failure. If the connector cannot go on
  at all, the stream ends after it.
- **The span while Kyubi was down** is recorded as a `Downtime` gap
  (see below).

### Later: acknowledgements

`ConnectorEvent` is `#[non_exhaustive]`. ADR 0005's acknowledgement handle
will be added in M5 as a new variant or an optional field on `Reading`. That
is a further port change and gets its own ADR then.

## Consequences

- Connectors report missing data in the same stream as the data, in order,
  so the raw log shows a reading, then the gap, then the next reading.
- `FakeConnector` gains gap events and a shutdown future, so pipeline tests
  can cover gaps and clean shutdown without I/O.
- Every connector must implement draining on shutdown. For connectors with
  no queue of their own (Modbus polling), this is trivial.
- `Record::DataGap` changes shape, and its hash layout gains `cause`
  (ADR 0002, amendment 3).

## Alternatives considered

- **Yield `Record`.** Simpler, but a connector could then produce check
  results and tombstones.
- **A separate gap channel.** Readings and gaps would race. One stream keeps
  their order.
- **`close()` after the stream is dropped.** Loses queued readings without a
  trace (see context).
- **A runtime cancellation token in the port.** Ties core to tokio-util;
  a plain future does the same.

### Downtime gaps

After a restart, a connector cannot know by itself when each channel's data
stopped. From M4 (pipeline wiring), `kyubi-bin` reads the last reading of
each channel from the raw log at startup and gives it to the connector.
The connector's first event per channel is then a `Downtime` gap, from
that reading's `t_wall` to the moment the connector started. Any time
spent connecting after that is a `Disconnected` gap as usual. A channel
with no earlier reading (new in the config) gets no downtime gap. The
`GapCause` code exists from M2, so the encoding changes only once
(ADR 0002, amendment 3).

### As built (M4, `kyubi run`)

- `OpcUaSource::with_last_seen` takes the map; `kyubi-bin` builds it by scanning the raw log
  from the newest record back, in growing windows, until every configured channel is found.
- A channel's time is its last **reading, or the end of its last gap if later**. After a graceful
  stop the closing gap (ADR 0013, shutdown tail) already covers last reading to stop, so the
  restart's `Downtime` gap runs from the stop to the start and the two do not overlap. After a
  crash there is no closing gap, and the last reading is used as above.
- A channel whose time is not before the start gets no gap. The channel's next gap then begins
  at the start, not at the old time.
- "Newest" is log order. Backfilled readings (ADR 0015) are sealed late but carry their arrival as
  `t_wall`, so log order and `t_wall` agree and a recovered source time never moves the
  `Downtime` gap back (ADR 0015, "As built: last seen after backfill").
