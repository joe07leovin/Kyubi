# ADR 0005: Front door and Python sidecar

> **Current reading (2026-11-08):** Historical generic telemetry sidecar wire proposal is not
> the shipped business wire contract. Implemented loopback business ingress is defined by 0029
> and its strict submission/receipt contract; do not assume the proposed dedupe window or
> Modbus/MQTT Sources exist.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-10-29
- **Milestone:** M5 (after M4 and M4b)
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

Kyubi's built-in Rust connectors cover OPC UA, Modbus and MQTT/Sparkplug.
Customers also have odd or one-off sources: a vendor SDK that only exists in
Python, a CSV drop, a serial device behind a script. Writing a Rust connector
for each is too slow and too costly. Those sources need a way in that keeps
every Kyubi guarantee: store first, nothing silently lost or duplicated,
nothing written back to a plant system.

## Decision

Kyubi Edge gets a **front door**: a small HTTP endpoint where a local
**sidecar** process posts readings. We provide a Python sidecar template.
**Built-in Rust connectors stay the default** for OPC UA, Modbus and MQTT; the
sidecar is for sources they do not cover.

### Rust side: `IngestConnector`

- **It is a connector.** `IngestConnector` implements the `Connector` port,
  so its readings go through the same pipeline as any other: sealed by the
  edge into `<edge>/raw`, buffered, forwarded.
- **`POST /ingest`** accepts one message:

  ```json
  {
    "v": 1,
    "message_id": "018f6b2e-7c4a-7d1e-9a3b-5f2c1e0d4b6a",
    "device": "scale-07",
    "address": "weight",
    "encoding": "f32be",
    "value": 12.5,
    "time": "2026-10-29T12:00:00.123Z",
    "quality": {"class": "good", "status": 0}
  }
  ```

  - `v` versions the message format; only `1` is accepted for now.
  - `message_id` is chosen by the sender, once per reading, and reused on
    every retry: 1 to 64 printable ASCII characters, unique within the
    edge's raw log. A UUID (36 characters) fits; the sidecar template
    generates one by default (UUIDv7). It is stored with the reading as
    `source_id` (ADR 0002, amendment 2).
  - `encoding` is one of the `PayloadEncoding` names; `value` must fit it
    (`f32be` a finite number, `i16be` and `u16be` integers in range, `json`
    any JSON value, `bytes` base64).
  - `time` is the device's own timestamp (stored as `t_origin`, advisory);
    Kyubi stamps `t_wall` and `t_mono` on receipt.
  - `quality` is optional: `class` is `good`, `uncertain` or `bad`; `status`
    is the source's own code (`u32`), kept as is. Stored as
    `source_quality`; absent means the source reported none, which is not
    the same as `good`.
- **Respond only when durable.** The response is sent after the batch holding
  the reading has been synced, and carries its `RecordRef`:
  `200 {"record": "pbg-salts-edge01/raw#1234", "duplicate": false}`.
- **Deduplicate on `message_id`, durably.** A repeated `message_id` with the
  same content returns `200` with the original `RecordRef` and
  `"duplicate": true`; nothing new is stored. The same `message_id` with
  different content is `409 Conflict`.
  - Because `message_id` is sealed with the reading, deduplication survives
    a restart: the front door keeps an index from `message_id` to
    `RecordRef` and rebuilds it on open by replaying the window of the raw
    log.
  - **The window is 72 hours or 5 million ids, whichever is reached first**;
    both are configurable.
  - **A repeat outside the window is stored as new.** Kyubi cannot tell it
    from a new reading.
  - **The window must be longer than the longest a sidecar can buffer while
    offline.** That is why the sidecar enforces the same limit (below).
- **Strict validation.** Unknown fields, a wrong `v`, an unknown `encoding`, a
  value that does not fit its encoding, a malformed time, or a channel not in
  `channels.toml` are `400` with a machine-readable reason. Oversized bodies
  are `413`.
- **Back-pressure is explicit.** When the pipeline's bounded channel is full,
  the answer is `429` with `Retry-After`. Nothing is queued without bound,
  and nothing is dropped silently.
- **Authentication.** A bearer token per sidecar now: stored hashed in the
  config, compared in constant time, revocable. mTLS replaces it later, using
  the same identity scheme as the edge-to-cloud link (ADR 0004).
- **Read only toward the plant.** The front door accepts data into Kyubi.
  There is no endpoint that writes to a device.

### Python side: `sidecars/python-template`

A starting point copied per source, not a framework:

- **A small package** (`kyubi_sidecar`): builds and validates v1 messages,
  assigns a `message_id` once per reading, and posts them.
- **Retries:** exponential backoff with jitter on network errors, `429` and
  `5xx`, honouring `Retry-After`. The same `message_id` is reused, so retries
  are safe. A `400` or `409` is not retried; it is logged as a bug.
- **A small local buffer:** readings are written to a bounded local buffer
  (SQLite) before the first send attempt and removed only on `200`, so a
  sidecar restart or an edge outage loses nothing. When the buffer is full,
  the sidecar stops reading the source and logs it; it never discards
  readings silently.
- **No re-sends older than the dedup window.** A buffered reading whose
  `message_id` was first sent longer ago than the front door's window
  (default 72 h, configured to match) is not re-sent: the sidecar moves it to
  a dead-letter table and logs it as an error, so it is visible, never
  silently dropped, and never stored twice. Operators decide what to do with
  it.
- **The dead-letter table is bounded too.** It has a configured size limit
  (count and bytes). The sidecar raises an alarm when it is near full
  (default 80%) and again when it is full. When it is full, the sidecar stops
  reading the source and logs it, the same as for a full buffer; it never
  discards dead letters.
- **Pushing dead letters in is an explicit operator action.** A sidecar
  command (for example `kyubi-sidecar dead-letter push --operator <name>
  --reason <text> [--before <time>]`) re-sends selected dead letters with a
  `late` field naming the operator and the reason. The command logs every
  reading it pushes. The front door stores each one flagged as **outside the
  dedup window**, so anyone reading the log knows it may duplicate a reading
  stored earlier. A pushed reading whose `message_id` is still inside the
  window is answered as a duplicate as usual, so a push made by mistake
  stores nothing twice. Without the command, nothing leaves the dead-letter
  table.
- **A Dockerfile:** slim base, non-root user, no build tools in the final
  image.
- **Example config:** front-door URL, token from an environment variable or a
  mounted secret file, buffer path and size, source settings.
- **An OPC UA example** using `asyncua`, for a server the built-in connector
  cannot handle (for example an unusual security profile). It shows the
  pattern; the built-in connector remains the default for OPC UA.
- **A GitOps note:** run the sidecar next to Kyubi Edge (same pod or host),
  with the token as a secret, the buffer on a persistent volume, and image
  tags pinned; changes go through the repository like any other deployment.

## Consequences

- New sources can be added in hours, in Python, without changing Rust code.
- Every sidecar reading is sealed, deduplicated, and acknowledged only when
  durable, so the guarantees hold end to end.
- The edge now listens on a port, which ADR 0004 ruled out (open question 1).
- A second deployment artifact per odd source, owned by whoever writes it.

## Alternatives considered

- **Python bindings to the Rust core.** Ties sidecars to Rust builds and
  ABI; an HTTP boundary keeps them independent.
- **Sidecar writes to the WAL directly.** Bypasses sealing, validation and
  single-writer ownership of the log.
- **MQTT as the front door.** Possible later, but adds a broker for the
  simplest case, and acknowledgement-on-durability is harder to express.

## Open questions

These need a decision before M5 is built; the first two affect earlier work.

1. **The edge listens on a port.** ADR 0004 says the edge has no listening
   ports. Proposal: the front door binds to `127.0.0.1` by default (sidecar on
   the same host or pod); binding to the site network is an explicit
   configuration choice; it is never exposed to the internet. ADR 0004 is
   amended to say "no inbound connections from outside the site".
2. **Acknowledging durability needs a path back from the WAL.** The
   `Connector` port is one-way: it streams readings out and learns nothing
   about their fate. To answer with a `RecordRef` after sync, each reading
   needs an optional acknowledgement that the writer completes after the
   batch is durable. Proposal: connector stream items carry an optional,
   runtime-neutral completion handle defined in core; built-in connectors
   pass none. That is a port change (ADR 0001).
3. **Deduplication must survive restarts.** *Resolved.* `message_id` is
   sealed with each reading as `source_id` (ADR 0002, amendment 2, made
   before any real data), so the dedup index is rebuilt from the log on open.
   The window is 72 hours or 5 million ids, and the sidecar never re-sends
   anything older (see above).
4. **How a late reading is flagged in the log.** *Resolved.* A new
   optional field on `RawReading`, `late` (operator and reason), sealed
   with the reading (ADR 0002, amendment 3, made before any real data). The
   reading and its flag are always read together. The front door sets it
   from the message's `late` field.
