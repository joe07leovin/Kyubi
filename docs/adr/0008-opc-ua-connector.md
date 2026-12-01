# ADR 0008: OPC UA connector

> Task 004 amendment: collector configuration now uses only pinned `[[source]]`
> packages. Historical native configuration examples below document the adapter
> internals, not an accepted channels.toml format. See the native package README
> and docs/adapter-connection-setup.md for current commands.

> **Current reading (2026-11-08):** Native Source implemented with pinned SDK, read-only
> session, history and reviewed declaration settings. Shared certificate mechanism is 0031;
> concrete SDK/trust rules remain adapter-owned. Security advisory discussion is historical
> assessment, not a fresh vulnerability clearance.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

## Captured delivery sizing policy (2026-11-06)

The historical four-publish margin and 32-value floor below remain the shipped
defaults, now generated from adapter-owned declarations. Positive per-device
settings control initial validation and server-revised automatic sizing through
the existing file/F1 reviewed connection workflow. At least one publish's estimated
values remains the mathematical minimum. Lower explicit sizing policies can
produce more recorded Overflow gaps; byte caps and ordered gap evidence remain
unchanged. Legacy constants/helper APIs describe the declared default policy,
while runtime consumers use their captured connection policy. Historical
configuration and revision bytes are not rewritten. See the
[setup guide](../adapter-connection-setup.md) and
configuration audit for evidence and remaining work.

- **Status:** Accepted (end of M2, 2026-10-30)
- **Date:** 2026-10-29
- **Milestone:** M2
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

M2 is done when readings from an OPC UA server land in the log. The
connector implements the `Connector` port (ADR 0007) with `async-opcua`. It
has to discover nodes, subscribe (report by exception, not polling), use
proper security at real sites, survive disconnects without going silent,
and never write to the plant.

Before deciding, a spike ran `async-opcua` 0.19.0's client against its own
in-process server: subscribing, stopping and restarting the server with a
different namespace order, and cutting the network through a TCP proxy while
the server kept running. The findings shape most decisions below.

### Spike findings (async-opcua 0.19.0, released 2026-07-18)

1. **Packaging.** Features `client` and `server`. Pure-Rust crypto (`rsa`
   0.9, RustCrypto); no OpenSSL. About 200 crates in the tree. No crate in
   it declares a minimum Rust version above ours (1.89); `async-opcua`
   declares none.
2. **Session events.** The session event loop reports `ConnectionLost`,
   `BeginConnect`, `ReconnectFailed` (once per attempt), and
   `Reconnected(NewSession | ReactivatedSession)`. It also reports every
   publish response (`Subscription(Publish)`) and keep-alive. Reconnect
   backoff is exponential and can retry forever. It has no jitter.
3. **Its subscription recreation is unsafe for us.** After a new session it
   recreates monitored items with the node ids it stored, including their
   namespace *index*. A server restarted with a different namespace order
   then gets items on nodes that do not exist, or on different nodes. In
   the spike this produced no data and no error.
4. **Bug: after a reactivated session, publishing never resumes.** The
   subscription loop is rebuilt in a state where it only publishes after an
   external trigger, and reactivation sends none. Keep-alives keep
   succeeding, so the session looks healthy while no data arrives.
   Calling `Session::trigger_publish_now()` on `ReactivatedSession`
   restarts it (verified). Reproduced on macOS and on Linux (Docker). To be
   reported upstream (`docs/upstream/async-opcua-issue.md`).
5. **Endpoint URL.** When it picks an endpoint from the server's list, it
   replaces the advertised host with the configured one but keeps the
   advertised port. Behind port mapping (Docker, NAT) it connects to the
   wrong port.
6. **Status codes arrive as the full `u32`.** After values were discarded
   (queue size 1, network cut), the next value carried the overflow bit
   `0x80`.
7. **Values re-encode exactly, with one trap.** `Variant::encode` gives the
   OPC UA Binary form (type byte, then little-endian value). The convenience
   `encode_to_vec` discards the encoder's error and would return truncated
   bytes, so the connector never uses it (found in M2 step 4).
8. **Certificates.** Trust is a list of exact certificates (`pki/trusted`,
   `pki/rejected`), checked with hostname, application URI and validity
   dates. No CA chains, no CRLs. The deprecated policies `Basic128Rsa15`
   and `Basic256` are still offered.
9. **Write paths are wider than `Session::write`.** Public request builders
   (`Write`, `Call`, `HistoryUpdate`, `AddNodes`, ...) and
   `Session::channel().send()` reach the same services.
10. **Test server.** `ServerBuilder` with `simple_node_manager`, started with
    `run_with` on a listener bound to port 0, stopped with
    `ServerHandle::cancel`. The `NodeManager` trait has one method per
    service (`write`, `call`, `history_update`, `add_nodes`, ...), so a
    recording wrapper can see every write attempt. Generating a key pair
    takes about 5 s in a debug build.
11. **RSA comes only from the `rsa` crate.** `async-opcua-crypto` has no
    features and no other backend: `rsa` 0.9 is a hard dependency of every
    secured connection. `rsa` is subject to RUSTSEC-2023-0071 (Marvin attack:
    private-key timing leak, observable over the network). The advisory has
    no patched version; as of 2026-09-12 it lists both 0.9.10 and the 0.10
    release candidates as affected. The risk is assessed under Security
    below.
12. **`GetEndpoints` retries with the session's retry policy** (found in M2
    step 7). With the policy "forever", asking an unreachable server for its
    endpoints never returns. The session wrapper asks with a second client
    whose retry limit is 0, bounded by `timeouts.connect_ms`, so connecting
    fails fast and the caller decides when to retry.
13. **Only the first resolved address is tried** (found in M2 step 7).
    `localhost` resolves to `::1` first on macOS, so a server published on
    127.0.0.1 only is refused. The wrapper connects through its own
    connection source (`opcua/transport.rs`, the library's `StreamConnector`
    with its own TCP connect). It resolves the host and tries each address
    in turn, for `GetEndpoints` and for the session alike. The endpoint URL
    is left as configured, so the server certificate is still checked
    against the configured host name. If every address fails, the error
    names each one and why.
14. **During an outage the event loop reports no failed attempts** (found
    in M2 step 9). The library's channel connect retries internally with
    the session's retry policy, so a reconnect that keeps failing stays
    inside one attempt and `ReconnectFailed` never surfaces. The repeat
    gaps are therefore driven by a timer, not by events.
15. **`ReadOnlySession::connect` was not provably `Send`** (found in M2
    step 9) once `GetEndpoints` used a `StreamConnector` built on a
    function pointer: rustc reports "implementation of `Send` is not
    general enough" through the library's generic code. Wrapping the
    connector in our own type whose `connect` states `Send` fixes it; a
    compile-time test keeps it so.
16. **Closing** (found in M2 step 9): the library sends `CloseSession`
    twice, may drop the connection without `CloseSecureChannel`, and its
    publish loop may send one last `Publish` after `CloseSession`.
17. **`opc-plc` reports faster than asked** (found in M2 steps 8 and 9):
    with 250 ms requested, StepUp arrives about every 100 ms, several per
    publish, and the server sets the overflow bit now and then. During an
    outage it seems to keep only the latest value per item. So the default
    delivery queue, sized from the configured rates, can overflow on one
    publish (`subscribe.rs` dropped 1 value in 2 of 5 runs with 3
    channels). It revises the sampling interval to what was asked (250 ms)
    and the queue size to 10, so the revised rates do not show this either.
    **Closed** (after M2 step 9): the default queue is sized from the
    server's revised rates with a margin of 4 publishes and a floor of 32
    values ("As built (after M2 step 9)" below).
18. **The server ends a subscription that outlives its lifetime** (found in
    M2 step 9). With no publish request for its lifetime count, the server
    deletes the subscription even though the session survives. `opc-plc`
    raises a lifetime below 10 s to 10 s (30 intervals of 250 ms, 7.5 s,
    became 40; 30 of 100 ms became 100), so its shortest lifetime is
    10 s. After the
    reactivation, the first publish response carries a
    `StatusChangeNotification` with `BadTimeout`, and later ones say there
    are no subscriptions. The connector must replace the subscription; the
    library does nothing.
19. **`opc-plc` will not present an expired certificate** (found in M2
    step 10). Given one with `--applicationcertfile`, it imports it but
    then creates and uses its own self-signed certificate if the given one
    has expired, or expires within some time: 10 s, 20 s, 30 s and 60 s
    were all replaced; one valid for a year was used. Expiry can therefore
    not be tested against it in a test of reasonable length; the expiry
    check is tested on a real expired certificate without the server
    ("As built (M2 step 10)").
20. **A failed secure-channel open is invisible too** (M2 step 10). Like
    other connect failures (finding 14), an untrusted server certificate
    found while opening the channel stays inside the library's retries.
    The connector therefore checks the certificate itself, before the
    session is built.
21. **`opc-plc` sometimes skips a value**
    (found in M2b steps 4+5, settled in ADR 0013 "Open loss"). At sampling
    0, `StepUp` went 39 → 41 with no gap about 2.7 s after a restart, and
    once 11 → 13 at the first values. The test proxy read every
    `PublishResponse`: 40 was **never on the wire** (source timestamps 39
    at …368, 41 at …579, 211 ms apart against the usual 100 ms), and over
    the run the wire and the log held the same 2291 values. The server
    skipped it; Kyubi lost nothing. In 100 restarts with the wire
    recorded, 3 skips of one value each (1 → 3, 39 → 41, 49 → 51), every
    one within about 5 s of the server starting, none ever on the wire;
    the wire and the log held the same values (2291 and 2297) in both
    runs. **Not only at start-up** (corrected in M2b step 6): a later run
    saw 322 → 324 and 1211 → 1213 about 30 s and 2 min after the server
    started, again never on the wire, the two source timestamps about
    230 ms apart. `opc-plc`'s `StepUp` timer occasionally ticks twice
    between two samples; roughly one value in a thousand to a few
    thousand. Every sawtooth check against `opc-plc` therefore judges
    its violations against the wire.
    **Kyubi records what the server samples; changes between samples
    are never seen** (see "Configuration"), and a server
    may also not report every change.
22. **Publish requests: few in flight, and a spin after a refusal**
    (found in M2b step 7). The library keeps two publish requests in
    flight while the round trip is short, and raises that
    (`ceil(round trip / publishing interval) × 2`) only after a keep-alive
    read has measured a long round trip; a server under sudden latency runs
    out of requests meanwhile and discards values. After a
    `BadTooManyPublishRequests` it holds back until the next answer, but a
    `trigger_publish_now()` during that time is never marked seen: its
    event loop wakes on it again at once, busy, until an answer comes
    (about 900 debug lines a second). Keeping more requests in flight with
    `trigger_publish_now()` therefore makes the library spin; that work is
    parked (ADR 0013, step 7) until the library marks a skipped trigger seen.
    To raise upstream with finding 4: the issue text is
    [docs/upstream/async-opcua-finding-22.md](../upstream/async-opcua-finding-22.md).
23. **Host sleep ends the session; stale acks follow** (overnight run,
    2026-11-01). Against `opc-plc` in Docker Desktop on a Mac, the server
    closed the session 12 times in 9 h 40 min, irregularly (15 to 87 min
    apart). Each close checked came 9 to 30 s after a macOS DarkWake ending a
    ~16 min Maintenance Sleep (`pmset -g log`); the server's log is silent
    through each sleep (not even its per-minute stats), then logs
    `Subscription ABANDONED` and `Session CLOSED` (session timeout, 60 s).
    Not ours, not an `opc-plc` limit: the host sleeps. Two side effects:
    as the host falls asleep the Docker VM's clock lags, the client renews
    its secure-channel token on every request (`DateTime::now()` minus the
    server's `CreatedAt` exceeds 75 % of the lifetime; skew is ignored
    because `ignore_clock_skew` is off); and macOS stops the monotonic
    clock in sleep, so our dead-session watchdog does not fire. The library
    then reconnects in the same session object (`BadSessionClosed`, new
    session, <1 s), and its first publish carries the acks it queued for
    the subscription the server dropped: `Server rejected ack … BadSubscriptionIdInvalid`.
    With `recreate_subscriptions(false)` (finding 3) nothing clears that
    queue, and no public API does; the warning is harmless (one line per
    reconnect, the server ignores the acks) and stays until upstream clears
    acks on a new session (to raise with finding 4). A frozen client
    (`kill -STOP` past the session timeout) does not reproduce it: the
    watchdog's clock keeps running, so a fresh client is built. Long runs
    on a Mac use `caffeinate -s`; edge hosts do not sleep.

## Decision

### Library

- **`async-opcua` pinned to `=0.19.0`**, feature `client` only. The pin is
  exact because two workarounds below depend on its behaviour. An upgrade
  is a reviewed change that reruns the reconnect tests.
- **Plan B: open62541 through its Rust bindings** (`open62541` 0.12, over
  `open62541-sys`, with the `mbedtls` and `tokio` features). We switch if
  any of these happens:
  - an async-opcua defect causes data loss that we cannot work around;
  - the RSA advisory below becomes exploitable in our setting;
  - the project stops being maintained.

  The bindings crate holds the `unsafe` code, so our crate still forbids it.
  The cost is a C toolchain and CMake in every build, including the
  container image (M4b). The connector's design (events, gaps, config,
  read-only wrapper, tests) does not depend on the library. Only the
  `opcua/session.rs` module and the mapping from library types would be
  rewritten. Before switching, check mbedTLS's RSA against the Marvin
  attack too.

### Addresses

- **A channel's address is a node id with its namespace URI**:
  `nsu=<uri>;<id>`, for example
  `nsu=http://www.prosysopc.com/OPCUA/SimulationNodes/;s=Counter1`.
  Namespace 0 (the OPC UA standard namespace) may be written `i=2258`.
- **The index is looked up on every new session** from the server's
  `NamespaceArray`. A namespace URI the server does not know is an `Err`
  for that channel (the other channels continue).
- The `ChannelId` therefore never depends on the server's namespace order.

### Session, reconnect and subscriptions

- **The library reconnects; we rebuild.** Retries are unlimited, with
  initial and maximum delay from the config. The library's own subscription
  recreation is off (finding 3).
- **On a new session**, the connector reads the `NamespaceArray`, resolves
  every channel, and creates the subscription and monitored items afresh.
  The server sends each item's current value, which is stored as a normal
  reading.
- **On a reactivated session**, the server still has the subscription. The
  connector calls `trigger_publish_now()` (finding 4), and values the server
  queued during the outage arrive with their own source timestamps.
- **One subscription per device**, with the device's publishing interval.
  **One monitored item per channel**, with its sampling interval and queue
  size, `discard_oldest = true`, and data change trigger `StatusValue` (the
  OPC UA default: a report only when the status or the value changes). No
  deadband: every change is stored. Timestamps to return: `Source`.
- **Jitter** (changed in M2 step 9; first decided "no jitter"). Each
  reconnect attempt waits its exponential delay plus a random share of it,
  up to `reconnect.jitter_percent` (default 50). The library's backoff has
  none and no hook for it, so the share is added by our connector, which
  the library calls for every attempt (`JitteredConnector`). The library
  keeps doing the reconnecting, so a reactivated session keeps the
  server's subscription and the values it queued.
- **The configured URL is the one connected to.** The connector gets the
  endpoint list from the configured URL and picks the endpoint matching the
  configured mode and policy. It replaces that endpoint's URL with the
  configured one (finding 5), then connects to it directly.

- **As built (M2 step 8):** `opcua/subscription.rs`
  (`DeviceSubscription`) and `opcua/queue.rs`.
  - **Create.** Reads the `NamespaceArray`, resolves each channel, and
    creates one subscription with the device's publishing interval
    (keep-alive count 10, lifetime count 30; from step 9 the lifetime is
    `subscription_lifetime_s`) and one monitored item per
    resolved channel. A channel whose namespace is unknown, or whose item
    the server refuses, is listed in `rejected()` and logged; the others go
    on.
  - **Explicit filter.** Each item gets a `DataChangeFilter` with trigger
    `StatusValue` and no deadband. The library's generated default trigger
    is `Status`, so the filter is set, not left to the default. The client
    handle is the channel's index + 1, which maps reports back to channels.
  - **The delivery queue size is checked at startup.** One publish's worth
    is estimated per device: for each channel, the publishing interval over
    its sampling interval, rounded up, at most its `queue_size`, summed. A
    configured `delivery_queue_size` below twice that is refused, and the
    error names the minimum; left out, it is twice that. Twice, because a
    server may sample faster than asked: with 250 ms requested, `opc-plc`
    sent StepUp twice per publish. (Replaced after step 9: see "Delivery
    queue sized from the server" below.)
  - **The delivery queue** (`delivery_queue_size` per device) sits between
    the library's callback and `next()`. The callback
    runs in the session's event loop, so it only stamps the value with the
    injected `Clock` and pushes; it never waits. When the queue is full,
    the value is dropped and counted (`overflow().dropped()`), a warning is
    logged, and an overflow mark is placed where the value would have been.
    `next()` reaches the mark exactly there, after every value queued
    before the drop and before any queued after it, and yields an
    `Overflow` gap from the channel's last queued reading to the last
    dropped value (`overflow().gaps()` counts them). Further drops of the
    same channel join an open mark until a newer value of that channel is
    queued. A channel with no value queued yet counts from the queue's
    creation. So a slow consumer loses values but never goes silent.
  - **Mapping happens in `next()`**, not in the callback: the server's
    overflow bit becomes an `Overflow` gap before the reading, a type
    mismatch is counted and logged once per channel, and a value that
    cannot be re-encoded becomes an `EncodeFailure` gap (the alarm comes
    with M4).
  - **Not yet:** reconnects (new or reactivated sessions), the
    `Disconnected` and `Silence` gaps, and shutdown. Those come with the
    connector itself.
  - **Tests against `opc-plc`** (`tests/subscribe.rs`, publishing every
    250 ms):
    - Changed values arrive, each once. StepUp (about ten changes a
      second) comes in rising order with rising source timestamps;
      RandomSignedInt32 and AlternatingBoolean never repeat a value. The
      wire shows `CreateSubscription`, `CreateMonitoredItems`, `Publish`
      and `DeleteSubscriptions`, and no write or call.
    - Unchanged values send nothing: the server's product name and state
      give one reading each, the value at creation, in 4 s (16
      publishing intervals), while publish requests keep going.
    - A slow consumer: five fast channels (about 30 values a second, 8
      per publish), a queue of 50, and no reading for 4 s. Values are
      dropped, every counted gap is in the stream as `Overflow`, each gap
      starts at its channel's last reading and comes before its next one,
      and once the consumer keeps up StepUp keeps arriving (at least five
      readings after the last gap). A queue of 3 overflowed on every publish even while the
      consumer was reading, so the queue must hold at least one publish.

- **As built (M2 step 9):** `opcua/connector.rs` (`OpcUaConnector`, the
  `Connector` port), `opcua/backoff.rs`, and the jitter in
  `opcua/transport.rs`.
  - **Two tasks.** `run` spawns a driver that owns the session and the
    subscription, and a poller for the session's events, which must be
    polled for any service call to finish. The poller sends connection
    changes over a bounded channel of 64 (it waits only if the driver is
    that far behind; they are rare) and the time of the last publish
    response through a watch, which never blocks. The driver sends events
    to the stream over a bounded channel of 256; a slow consumer holds it
    up, and the delivery queue then overflows into `Overflow` gaps.
  - **Getting a session** is one `ReadOnlySession::connect` at a time,
    retried with the jittered backoff. Failures of our own configuration
    (client certificate, password file, client setup) end the stream after
    an `Err`; no matching endpoint is reported once and retried; anything
    else is retried quietly. `connect()` makes the first attempt and
    returns an error only for the first two kinds.
  - **Readings first, then the gap.** Before recording Disconnected or
    Silence gaps, the driver hands over everything the subscription has
    already received. Otherwise a reading received just before the loss
    would come after the gap that should follow it. The tests found this.
  - **Gap channels** are the monitored channels of the current
    subscription; before the first subscription, every configured channel.
  - **New session:** the old subscription is deleted (the library then
    forgets it, which closes its queue), what it still holds is handed
    over, and a new one is created; `DeviceSubscription::create` reads the
    `NamespaceArray` again and resolves every channel by URI. Each
    channel's last reading carries over, so gaps and overflow marks in the
    new subscription start from it. If creating fails, it is retried after
    `reconnect.initial_ms`. **Reactivated session:**
    `trigger_publish_now()`.
  - **Watchdog:** the window is (10 + 1) × publishing interval. The first
    window: Silence gaps and a publish trigger. The second in a row:
    Silence gaps again, and the subscription is replaced. Bounded by the
    timeouts (`close_ms` for the delete, `connect_ms` for the create), so a
    frozen server cannot hold the driver.
  - **The server ending the subscription** (finding 18) is acted on at
    once: a bad `StatusChangeNotification` closes the subscription's
    delivery queue, and a closed queue makes the driver replace the
    subscription (delete, so the library forgets it, then create). Before
    this, only the watchdog noticed, two windows later: in a test without
    the reactivation trigger, recovery took about 11 s after the
    reconnect, and an earlier run gave up after 20 s. Now it takes about
    6 s (one window, then the server's answer).
  - **Shutdown:** hands over what is queued, closes the session (bounded
    by `close_ms`), hands over what arrived while closing, waits for the
    events to end (or aborts the poller if closing failed), and records a
    final Disconnected gap if the connection was down.
  - **Tests against `opc-plc`** (`tests/reconnect.rs`, publishing every
    250 ms, heartbeat 1 s):
    - Network cut through the proxy (cut and refuse for 3.5 s): a gap per
      channel at the loss, repeats, a closing gap, all from the channel's
      last reading; one `CreateSession`, a second `ActivateSession`, one
      `CreateSubscription` (reactivated), and readings resume, which they
      only do because of the publish trigger (finding 4). Whether a value
      sampled during the cut arrives is not checked: it depends on timing
      (finding 17), and it failed 1 of 20 runs.
    - The watchdog alone (regression test): the same cut with the
      reactivation trigger switched off
      (`without_reactivation_trigger_for_tests`). Nothing is published
      after the reconnect, until the watchdog's Silence gaps and trigger;
      the subscription is replaced if the server has ended it; readings
      resume.
    - Server restart (`docker restart`, own container): the same gaps,
      though a repeat is not required (a restart can take as little as the
      1 s heartbeat; it failed 1 of 4 runs when it was);
      after the last `CreateSession`, `DeleteSubscriptions`, a `Read` of
      the namespace array, `CreateSubscription`, then
      `CreateMonitoredItems`; and every channel reads again after its
      closing gap, which on a restarted server can only come from the
      rebuilt items. (A check that StepUp starts over was removed: on a
      fresh container the counter is small before the restart and counts
      up again by the time the new items report, so it failed by timing.)
    - Every test against `opc-plc` holds a 2-minute limit
      (`support/limit.rs`): if it is still running then, the test binary
      prints its name and exits with a failure, so a hang fails the gate
      instead of blocking it.
    - Stall (`docker pause` for 7 s, own container): two or more Silence
      gaps per channel, no Disconnected gap, the subscription replaced on
      the same session, and readings resume.
    - Shutdown while connected: the stream ends within 5 s and the session
      is closed. Shutdown during a cut: the stream ends with a Disconnected
      gap per channel up to the stop.
  - **Test infrastructure:** the proxy can `cut()` (abort every relay,
    refuse new connections) and `restore()`. `opc_plc::private()` starts a
    container for one test on a fixed port, which `docker restart` keeps;
    without `--rm`, since Docker sometimes removed an `--rm` container
    during a restart. `KYUBI_TEST_LOG=1` prints Kyubi's and the
    library's session and subscription logs from a test (`support/trace.rs`).
  - **Subscription lifetime** (decided in M2 step 9): configurable per
    device as `subscription_lifetime_s`, default 60 s, so that the server
    keeps the subscription, and the values it queued, through outages of
    up to a minute. It is converted to a lifetime count (publishing
    intervals, rounded up) and kept at least three keep-alive periods
    (30 intervals, the OPC UA minimum). Zero, or more intervals than a
    `u32` holds, is refused at startup. Before, the lifetime was fixed at
    30 intervals (7.5 s at 250 ms). The server may raise it (`opc-plc` to
    at least 10 s); the revised settings are logged when the subscription
    is created. The server ending it is still handled (finding 18).
- **As built (after M2 step 9): delivery queue sized from the server, and
  the server ending a subscription on purpose.**
  - **Delivery queue sized from the server.** Left out,
    `delivery_queue_size` is `DeliveryQueueSize::FromServer`: once the
    monitored items are created, one publish's worth is computed from the
    server's revised publishing interval (kept by the library) and each
    accepted item's revised sampling interval and queue size (an interval
    of 0, the server's fastest, is capped by the queue size). The queue
    gets 4 publishes' worth (`DELIVERY_QUEUE_MARGIN`: a server may report
    faster than its revised interval, finding 17, and the consumer may be a
    publish behind), and never fewer than 32 values
    (`DELIVERY_QUEUE_FLOOR`). Until then it has the same minimum for the
    configured rates. A configured size is checked at startup against that
    same minimum for the configured rates and refused below it; if the
    server's revised rates call for more, a warning is logged and the
    configured size is kept. `changed_values_arrive_each_once` no longer
    sets a size: the default (32) holds what `opc-plc` sends.
  - **The server ends the subscription on purpose**
    (`a_subscription_the_server_ended_is_replaced_on_the_same_session`):
    publishing every 100 ms with the shortest lifetime (`opc-plc` raises
    it to 10 s), an 11 s cut, and the watchdog switched off
    (`without_watchdog_for_tests`), so only the server's `BadTimeout`
    `StatusChangeNotification` can make the connector replace it. Checked:
    one `CreateSession`, the session reactivated, then
    `DeleteSubscriptions`, a second `CreateSubscription` and
    `CreateMonitoredItems`, and every channel reads again. Passed 4 of 4.
    It adds about 13 s to the gate.
  - **Closed in M2 step 12: the "5 s reconnect delay".** After a 3.5 s
    cut the reconnect seemed to come about 5 s after the network was
    back, though the backoff is at most 1 s plus jitter. Traced, it is
    about 5 s after the cut began, not after the restore ("As built (M2
    step 12)" under Testing). No defect; the draft issue was not filed.

### Gaps (silence is explicit)

All gaps are `ConnectorEvent::Gap` (ADR 0007), one per affected channel.

| When | Cause | Span |
|---|---|---|
| `ConnectionLost`, or the first connect fails | `Disconnected` | last reading → now |
| still reconnecting, every `gap_heartbeat` (default 60 s) | `Disconnected` | same `last_seen` → now |
| `Reconnected` | `Disconnected` | same `last_seen` → reconnect time |
| no publish response (data or keep-alive) for (max keep-alive count + 1) × publishing interval, and at least `timeouts.dead_session_ms` (ADR 0013, step 6), while the session looks healthy | `Silence` | last reading → now |
| our bounded queue between the library callback and the stream is full | `Overflow` | last reading handed over → now |
| a value arrives with the overflow bit set: the server discarded values | `Overflow` | previous reading → this one |
| a value cannot be re-encoded for storage (plus a warning alarm) | `EncodeFailure` | previous reading → now |

- **The stall watchdog** (the `Silence` row) is defence in depth against
  bugs like finding 4. It also calls `trigger_publish_now()`. If a second
  window passes with no response, it deletes and recreates the
  subscription. Since ADR 0013 step 6 the window is never shorter than
  the dead-session bound: a slow server or network delays every response,
  and a shorter window recorded Silence for values that were only late,
  and replaced subscriptions (once, the whole session) that were merely
  slow.
- **A channel's own bad status is not a gap.** A value with a Bad status
  (for example `BadCommunicationError` from the PLC behind the server) is a
  reading, stored with its quality. The source reported something.
- **Values queued on the server during an outage** may arrive after the
  gaps that cover them. Their `t_origin` lies inside the gap; the gap says
  what Kyubi received when, not what happened at the device.
- **Overflow bit.** Bit 7 (`0x80`) with InfoType `01` (DataValue), or with
  InfoType `00`: the spike's server sets it without the InfoType bits.

### Mapping a `DataValue` to a `RawReading`

- **Quality.** `class = QualityClass::from_opc_ua_status(code)`,
  `native = Some(code)`, the full `u32` including info bits. A `DataValue`
  without a status is Good (`0`), as OPC UA defines.
- **`t_origin`.** The source timestamp in milliseconds since the Unix epoch,
  rounded down; sub-millisecond ticks and picoseconds are dropped. A missing
  or null source timestamp gives `None`. The server timestamp is never used
  instead: it is not the device's clock.
- **`t_wall`, `t_mono`.** Stamped by the connector when the library hands
  the value over, from an injected clock.
- **`source_id`.** `None`. OPC UA data changes have no sender message id.
- **Payload.** The value exactly as received, re-encoded losslessly (ADR
  0002, amendment 3):

| OPC UA built-in type | `PayloadEncoding` |
|---|---|
| Boolean | `Bool` |
| SByte, Byte | `I8`, `U8` |
| Int16, UInt16 | `I16Be`, `U16Be` |
| Int32, UInt32, Enumeration values | `I32Be`, `U32Be` |
| Int64, UInt64 | `I64Be`, `U64Be` |
| Float, Double | `F32Be`, `F64Be` (bit patterns kept, NaN included) |
| String (not null) | `Utf8` |
| ByteString (not null) | `Bytes` |
| anything else: arrays, DateTime, Guid, LocalizedText, structures, null strings, no value | `Bytes` |

- **Implemented in `opcua/mapping.rs`** as a pure function
  (`map_data_value`): value, configured channel, receive stamps and the
  session's encoding context in; the reading and two flags out. The flags
  are a type mismatch (logged once per channel per session and counted) and
  the server's overflow bit (an `Overflow` gap before the reading).
- **A value that cannot be re-encoded** (`MappingError`) should not happen
  for a value the library has just decoded. If it does, the value is missing
  from the log, so the connector:
  - emits an `EncodeFailure` gap for the channel (`GapCause` code 5, ADR
    0002 amendment 5), from the previous reading to now;
  - raises a warning alarm, `AlarmKind::EncodeFailure { channel, reason }`
    at the device;
  - goes on with the stream.
- **The encoding is recorded per reading.** The configured encoding is what
  the channel is expected to carry. A scalar that does not fit it is stored in its actual neutral encoding;
  other values are stored as opaque `Bytes`, so nothing is lost or misread. This covers a server that
  changed the variable's type, and a Bad value with no value at all (the
  null Variant, one byte `0x00`). The `ChannelId` is the same either way.
  A type change is logged as a warning once per channel per session and
  counted.

### Browse

- Walks forward hierarchical references from `Objects` (or a configured
  root), returning Variables. Follows continuation points (`BrowseNext`) and
  releases them if it stops early. Stops at `max_depth` (default 10) and
  `max_nodes` (default 10 000), and says it stopped.
- Reads each Variable's `DataType` and `ValueRank` to suggest an encoding:
  the table above for scalars, `Bytes` for arrays.
- Addresses are returned in `nsu=` form.
- **Browse never subscribes.** Only channels listed in `channels.toml` are
  subscribed. `kyubi-bin browse --device <id>` prints a `channels.toml`
  snippet to review and paste.
- **As built (M2 step 7):**
  - `opcua/browse.rs` (`browse`, `BrowseReport::channels_toml`) and the
    `nsu=` ⇄ node id conversion in `opcua/node.rs` (`Namespaces`, from the
    `NamespaceArray` read at the start, with unit tests for a shifted array).
  - **Properties are skipped.** `HasProperty` targets (`EURange`,
    `EngineeringUnits`, ...) describe a node rather than measure anything.
    Objects and Variables are expanded (a Variable can have component
    Variables); Methods and other node classes are not asked for.
  - **Each node once.** The first path found wins. `max_nodes` counts
    Objects and Variables found, not the root. `max_depth` counts levels
    below the root; nodes at that depth are reported but not expanded.
  - **The order does not depend on paging.** Level by level; within a level,
    in parent order, then server order. Tested by browsing with one
    reference per request and comparing.
  - **Responses stay under the client's message limit** (5 chunks of
    64 KiB): at most 20 nodes and 100 references per request, and only the
    reference type, node class and browse name are asked for. The first
    attempt (100 nodes, 1000 references, every field) failed against
    `opc-plc` with `BadResponseTooLarge`.
  - **Encodings.** Built-in scalar types follow the mapping table;
    `Enumeration` and its subtypes are `i32be`. Any other type is decided by
    its nearest built-in supertype, found by browsing `HasSubtype` backwards
    (`Duration` is `f64be`, `LocaleId` is `utf8`, `UtcTime` is
    `bytes`). Abstract and structured types, and every non-scalar
    `ValueRank`, are `bytes`.
  - **Variables whose `DataType` or `ValueRank` cannot be read** are left out
    and listed in the snippet's header. `opc-plc` has two that need a
    secured channel.
  - **The snippet** is one `[[opcua.device.channel]]` per Variable, with a
    comment giving its path and type. A header gives the count, any limit
    reached and the nodes left out. Strings are escaped TOML, and control
    characters in comments become spaces. A unit test parses it back
    through the config validator. Against `opc-plc`, the 5439-channel
    snippet validated too.
  - **The command** is `kyubi-bin browse --device <id>`, with
    `--config` defaulting to `config/channels.toml`. The edge id comes from
    the top-level `[edge] id` of `channels.toml`, validated with the
    `EdgeId` rules (ADR 0004); `--edge` or `KYUBI_EDGE_ID` overrides it.
    With neither, the command fails and says where to set it: the id is
    part of the client's application URI, so there is no default. The
    snippet goes to stdout; logs (WARN and up) and a summary go to stderr.
  - **Timeouts are per device** (`timeouts = { connect_ms, session_ms,
    close_ms }`, each 30 000 by default, zero refused; `connect_ms` 10 000
    from M2 step 13). The wrapper bounds
    `GetEndpoints` by `connect_ms` and `close` by `close_ms`. The caller
    bounds waiting for the session by `session_ms`. An unreachable server
    is an error, not a hang.
  - **Tests against `opc-plc`** (`tests/browse.rs`): StepUp,
    AlternatingBoolean and RandomSignedInt32 are found from Objects with
    `u32be`, `bool` and `i32be`; continuation points give the same result;
    `max_depth` and `max_nodes` are respected and reported. Stopping early
    releases the open continuation point: from `Scalar_Static` (27
    Variables), five references per request and a limit of three, the one
    `BrowseNext` sent has `releaseContinuationPoints` set (decoded from the
    proxy's record). The first version of this test stopped at 25 nodes
    from Objects. Run 50 times, it failed 9 times: whether a continuation
    point is open when that limit is hit depends on the order the server
    lists references in, and `opc-plc` varies it between starts. That test
    now checks only that a release, if any, is the last `BrowseNext`. While the session is open, the request log shows only
    the services `Browse`, `BrowseNext` and `Read`. The one channel message
    allowed is listed by name: `OpenSecureChannel`, and only when its
    decoded request type is `Renew`. That is the token renewal the library
    sends at about 45 s (channel lifetime 60 s); it maintains the transport
    and calls no service. The step 6 test lists services and channel
    messages separately too.

### Security

- **Modes.** `None`, `Sign`, `SignAndEncrypt`. Policies:
  `Basic256Sha256`, `Aes128_Sha256_RsaOaep`, `Aes256_Sha256_RsaPss`. The
  deprecated `Basic128Rsa15` and `Basic256` are refused at config load.
- **`None` must be acknowledged.** The config needs
  `acknowledge_insecure = true`, and every connect logs a warning. The
  config type makes other states unrepresentable:

  ```rust
  pub enum Security {
      None(InsecureAcknowledged),
      Sign { policy: PolicyChoice, pki_dir: PathBuf },
      SignAndEncrypt { policy: PolicyChoice, pki_dir: PathBuf },
  }
  pub enum PolicyChoice { Strongest, Only(Policy) } // from M2 step 10
  ```

- **Server certificates are never trusted automatically**
  (`trust_server_certs = false`, verification on). An unknown server
  certificate is written to `pki/rejected/` and the connect fails with a
  typed error naming the file. An operator moves it to `pki/trusted/`.
  Hostname, application URI and validity dates are checked by the library.
  CA chains and CRLs are not supported by the library (finding 8): trust is
  per exact certificate.
- **Client certificate.** Created by an explicit command
  (`kyubi-bin cert create --device <id>`), never generated silently at
  startup. Its application URI is `urn:kyubi:<edge>:<device>`.
- **User identity.** `anonymous`, `username` (password read from a file or
  an environment variable, never inline in `channels.toml`), or `x509`
  (certificate and key files). At startup, a password file that its group
  or others may access (looser than `600`) is logged as a warning.
- **A rejected server certificate raises an alarm**, not only an error:
  `AlarmKind::ServerCertificateRejected { thumbprint, file }` at
  `AlarmSite::Device { log, device }`, severity Critical. The device sends
  no data until a human acts, and the cause may be a man in the middle.
  `log` is the edge's raw log, where the device's readings go. **Raised
  once per device** (changed in M2 step 10; first decided "retries raise
  it again, the collapser counts them"): later rejections are logged and
  reported on the stream, but one critical alarm already says what a
  human must do. Other connector problems (type changes, unknown
  namespaces) are logged and counted in M2 and become channel alarms in
  M4.
- **As built (M2 step 10):** `opcua/session.rs` (certificate check, typed
  errors, policy choice, password source), `opcua/certificate.rs`, the
  alarm in `opcua/connector.rs`, `kyubi-bin cert create`.
  - **Policy.** `policy` may be left out: the strongest the server offers
    is taken, in the order `Aes256_Sha256_RsaPss`, `Aes128_Sha256_RsaOaep`,
    `Basic256Sha256` (`PolicyChoice::Strongest`, `Policy::PREFERENCE`),
    which meets the condition "prefer `Aes256_Sha256_RsaPss`" below. A
    policy that is written is used exactly.
  - **PKI folder per device.** `pki_dir` holds `own/cert.der`,
    `private/private.pem`, `trusted/` and `rejected/` (the library's
    layout). Two devices with the same `pki_dir` are refused at startup.
    `trusted/` and `rejected/` are created before each secured connect.
  - **The server certificate is checked before the session is built**
    (finding 20), with the library's own check
    (`validate_or_reject_application_instance_cert`) on the certificate
    from the selected endpoint: trusted (an unknown one is written to
    `rejected/`), valid now, naming the configured host, and naming the
    server's application URI. The library checks it again when it opens
    the channel. Typed errors: `ServerCertificateUntrusted { thumbprint,
    file }`, `ServerCertificateExpired { thumbprint, not_before,
    not_after }`, `ServerCertificateHostname { thumbprint, host }`,
    `ServerCertificateInvalid { thumbprint, reason }`. The library checks
    trust before dates and host, so a certificate nobody trusted is
    reported as untrusted whatever else is wrong with it. All are
    "reported and retried": moving the certificate to `trusted/` heals
    the connector without a restart.
  - **Client certificate.** `kyubi-bin cert create --device <id>
    [--days 730] [--replace]`: RSA 2048 (every accepted policy allows
    it), valid two years by default, naming this computer's host names
    and addresses; the key is made readable by its owner only. It refuses
    to replace an existing certificate without `--replace` (rotation). It
    prints the certificate's path, thumbprint, application URI and expiry,
    and what to give the PLC's owner.
  - **Expiry warning.** `OpcUaConfig::startup_warnings` warns when a
    device's client certificate has expired or expires within 30 days, and
    names the command that replaces it.
  - **Password from the environment.** `password_env = "<VAR>"` instead of
    `password_file`; exactly one of the two. An unset variable is a typed
    error (`PasswordEnv`) when connecting, and stops the connector.
  - **Tests against `opc-plc`** (`tests/security.rs`, SignAndEncrypt, the
    strongest policy, a new certificate store and client certificate per
    test; the shared container's certificate names `localhost` and
    `127.0.0.1` via `--certdnsnames`):
    - an unknown server certificate is refused with
      `ServerCertificateUntrusted`, is in `rejected/`, stays refused while
      there, and once moved to `trusted/` the session connects and reads
      over the encrypted channel;
    - the connector raises one Critical `ServerCertificateRejected` alarm
      at the device in the edge's raw log, and none on its retries;
    - a trusted certificate that does not name `127.0.0.1` (a private
      container without `--certdnsnames`) is refused with
      `ServerCertificateHostname`.
  - **Expiry, not against `opc-plc`** (finding 19): the same check, on a
    real certificate whose validity ended an hour ago, trusted and offered
    in an endpoint description, gives `ServerCertificateExpired`; the same
    certificate valid now passes. The certificates are built in the test
    with `x509-cert` and `rsa`, the versions async-opcua already uses, so
    the window can be set to the second.

#### Risk: RUSTSEC-2023-0071 with Sign and SignAndEncrypt

- **What is exposed.** Only the client's private key: Kyubi is a client
  and holds no server key. The key is used to decrypt the server's
  `OpenSecureChannel` responses (RSA-OAEP under the policies we allow), and
  to sign our requests: PKCS#1 v1.5 under `Basic256Sha256` and
  `Aes128_Sha256_RsaOaep`, blinded PSS under `Aes256_Sha256_RsaPss`.
- **What an attacker needs.** A position on the network path between the
  edge and the server, and a very large number of timed decryptions.
  Decryption happens before the signature is checked, so an attacker who
  can inject responses can choose the ciphertext.
- **What limits it here:**
  - Asymmetric operations happen only when a channel is opened or renewed.
    Renewal is periodic, and every reconnect after a failure waits for the
    backoff (up to `reconnect.max_ms`). This allows thousands of attempts
    a day, not the millions a remote timing attack usually needs.
  - The classic Marvin target, PKCS#1 v1.5 decryption (`Basic128Rsa15`),
    is refused.
  - Each device has its own client certificate, so a recovered key
    impersonates one Kyubi client to one server. Kyubi never writes,
    but the key could still be used to read data, or to write if the
    server grants that user write rights. The read-only server user
    (above) limits this.
- **Assessment.** Low likelihood on a segmented OT network, high impact
  for that one client identity. Accepted for M2, with these conditions:
  - prefer `Aes256_Sha256_RsaPss` where the server offers it;
  - give the client user only read rights on the server;
  - make client certificates easy to rotate (`kyubi-bin cert create
    --replace`);
  - record the advisory as an explicit, justified exception in the M4b
    audit gate, re-checked at every async-opcua or `rsa` upgrade;
  - run an open62541 evaluation spike in M4b, before the first regulated
    site: the same milestone test against `opc-plc`, with SignAndEncrypt,
    through the `open62541` bindings. It measures the build cost (C
    toolchain, image size) and checks mbedTLS's RSA against the Marvin
    attack, so the decision to stay or switch is made on evidence;
  - switch to plan B if a practical attack against RSA-OAEP decryption or
    unblinded signing appears.

### Read only, enforced three ways

1. **One module owns the session.** `opcua/session.rs` holds the library's
   `Session` privately and exposes only: connect and close,
   `GetEndpoints`, `Browse` and `BrowseNext`, `Read` (namespace array, data
   types), `TranslateBrowsePaths`, and the subscription and monitored-item
   services. Nothing else in the crate can name the session.
2. **Clippy bans the write paths.** `clippy.toml` lists in
   `disallowed-methods` `Session::{write, call, call_one,
   call_get_monitored_items, history_update, add_nodes, add_references,
   delete_nodes, delete_references, channel}`. It lists in
   `disallowed-types` the request builders `Write`, `Call`,
   `HistoryUpdate`, `AddNodes`, `AddReferences`, `DeleteNodes` and
   `DeleteReferences`, and `AsyncSecureChannel`. The commit gate runs
   clippy with `-D warnings`, so any use fails the build. A compile-fail
   test also shows that the wrapper has no `write`.
3. **A test records every request on the wire.** The full lifecycle runs
   against `opc-plc` through the service-recording proxy (see Testing):
   connect, browse, subscribe, network cut, server restart, shutdown. The
   test asserts two things. Every request type is on the allowlist (no
   `Write`, `Call`, `HistoryUpdate`, `AddNodes`, `AddReferences`,
   `DeleteNodes` or `DeleteReferences`). And writable nodes still hold
   their values.

At sites, the connector should also log in with a user that the server
allows to read only. That is configuration, documented with the example.

As built (M2 step 5):

- **The wrapper is `ReadOnlySession`** in `opcua/session.rs`. `connect`
  returns it with `SessionEvents`, the library's event loop as a stream
  that the connector polls. It also exposes `trigger_publish_now` (finding
  4) and the encoding context for `map_data_value`. Server-assigned ids are
  newtypes (`SubscriptionId`, `MonitoredItemId`).
- **Clippy also bans the library's `Session` type** (`disallowed-types`).
  The one place that names it is the wrapper's private field, under
  `#[expect(clippy::disallowed_types)]`. So rule 1 is checked, not only
  followed. The `Write` and `Call` builders are banned twice: as types, and
  by their constructors in `disallowed-methods`. Clippy reports a path in
  `clippy.toml` that does not resolve, so a typo cannot quietly turn a ban
  off.
- **The compile-fail tests** (`tests/read_only_session.rs`, trybuild) show
  that the wrapper has no `write` and no `call`, and that its session
  field cannot be reached. Their `.stderr` files depend on the pinned
  toolchain; regenerate and review them when it changes.
- **Connecting checks before it touches the network.** A secured device
  without its client certificate and key in `pki_dir` gets a typed error
  that names both paths and the `cert create` command. A password file that
  cannot be read is also a typed error. One trailing line break in the file
  is not part of the password.
- **The endpoint must match mode, policy and login type.** An endpoint that
  lists no user token policies is taken to accept only anonymous logins. If
  none matches, the error lists what the server offers.
- **With security `None`,** the library still opens a certificate store and
  creates its folders. Each session gets a fresh temporary folder
  (`kyubi-opcua-insecure-*` in the system temp directory), removed when
  the session and its events are dropped. A killed process leaves its
  folder behind; `kyubi-bin` removes such folders older than 24 hours
  at startup. A live session holds an exclusive lock on a file in its
  folder (`.kyubi-in-use`), and the cleanup skips any folder whose lock
  is held. So a long-running session's folder is never removed by another
  process. Locks are released when a process dies, so its leftovers
  become removable. The library also logs a missing client
  certificate at ERROR, several times per connect. In this mode only, its
  code runs under a log filter (`opcua/insecure.rs`) that drops exactly
  those messages (matched by target, level and message start, for the
  pinned version) and passes everything else to the current subscriber.
  Secured sessions are not filtered: there a missing certificate is a
  typed error before connecting.
- **The `call` compile-fail test's `.stderr` mentions `Fn<_>`.** rustc,
  finding no method `call`, suggests calling the reference as a function.
  The test still proves the method does not exist: with one, the file
  would compile and the test would fail.

### Configuration (`channels.toml`)

```toml
[edge]
id = "edge-salts"        # ADR 0004 rules; --edge / KYUBI_EDGE_ID override it

[[opcua.device]]
id = "plc-salts-01"
endpoint = "opc.tcp://plc-salts-01.site.local:4840"
security = { mode = "sign_and_encrypt", policy = "Basic256Sha256" }
# security = { mode = "sign_and_encrypt" }   # no policy: the strongest offered, Aes256_Sha256_RsaPss first
# security = { mode = "none", acknowledge_insecure = true }   # simulator only
identity = { kind = "username", user = "kyubi-ro", password_file = "/run/secrets/opcua-salts" }
# identity = { kind = "username", user = "kyubi-ro", password_env = "PLC_SALTS_01_PASSWORD" }
# identity = { kind = "x509", cert = "/etc/kyubi/user.der", key = "/etc/kyubi/user.pem" }
pki_dir = "/var/lib/kyubi/pki/plc-salts-01"   # own/, private/, trusted/, rejected/; one per device
                                                 # `kyubi-bin cert create --device plc-salts-01`
publishing_interval_ms = 1000
subscription_lifetime_s = 60   # at least 3 keep-alive periods (30 publishing intervals)
reconnect = { initial_ms = 500, max_ms = 30000, jitter_percent = 50 }
timeouts = { connect_ms = 10000, session_ms = 30000, close_ms = 30000 }
gap_heartbeat_s = 60
# delivery_queue_size = 1000 # default: from the server's revised rates, 4 publishes' worth, at least 32; smaller is refused
browse = { root = "i=85", max_depth = 10, max_nodes = 10000 }

[[opcua.device.channel]]
node = "nsu=urn:plc-salts-01:model;s=Tank1.Level"
encoding = "f64be"
sampling_interval_ms = 500
# queue_size = 30   # default: timeouts.dead_session_ms / sampling, at most 200
```

- Parsed with `deny_unknown_fields` into validated, typed config (a builder
  for tests goes through the same rules). Rejected at load, with the device
  and channel named:
  - duplicate device ids;
  - two channels naming the same node, however spelled;
  - `ns=` indexes;
  - malformed node ids and endpoints;
  - unknown encodings or policies, and the deprecated policies;
  - `none` without `acknowledge_insecure = true`;
  - security settings that do not fit the mode (`policy`, `pki_dir` or
    `acknowledge_insecure` with the wrong mode);
  - a user name and password with `none`, since the password would cross
    the network unprotected;
  - zero intervals, counts and limits, and reconnect backoff that shrinks.
- **One spelling per node.** `nsu=http://opcfoundation.org/UA/;i=85` and
  `i=85` are the same node, and GUIDs are kept in lowercase. The canonical
  spelling is the `ChannelAddress`, so the `ChannelId` does not depend on
  how the address was written.
- A channel's `sampling_interval_ms` defaults to the device's publishing
  interval. `queue_size` defaults (since ADR 0013, step 6 follow-up) to
  enough values for `timeouts.dead_session_ms` at the sampling interval,
  at most 200 (sampling 0: 200), so that a server answering late but
  within the bound discards nothing; it was 10. A configured value below
  that is kept, with a startup warning; a server that keeps fewer than
  asked, or revises the sampling so the queue no longer covers the bound,
  is warned about when the item is created. A device may have no channels
  (browse only).
- **Kyubi records what the server samples; changes between samples are
  never seen.** Critical/counter signals: sampling 0 or ≥2× change rate.
  `sampling_interval_ms = 0` (accepted since ADR 0013, step 2) asks for
  every change at the server's fastest; sampling at exactly the change
  rate lost a value now and then in tests. The non-zero default stays.
  Even at sampling 0, a server may skip a change now and then
  (finding 21): a counter can jump by one with no gap (seen most after a
  restart), and Kyubi cannot see it, since the value was never sent.
- **`queue_size` bounds what the server keeps per channel during an
  outage**: about `queue_size × sampling_interval`. Past that the server
  discards the oldest values and sets the overflow bit, which becomes an
  `Overflow` gap.
- The connector crate owns the config types (serde); `kyubi-bin` reads the
  file and hands each device's section over.

### Testing

- **Every automatic OPC UA test runs against Microsoft's `opc-plc`** in
  Docker, locally and in CI: a server we did not write, built on the OPC
  Foundation's .NET stack. The image is pinned by digest. A test helper
  starts one container on a free port, shared by every test binary of a
  `cargo test` run (from M2 step 9; before, one per binary); tests that
  restart or pause the server get their own. The connector's
  configured-URL rule (finding 5) handles the container's advertised
  hostname.
- **No Docker is a failure, not a silent skip.** Without Docker the OPC UA
  tests fail with a message saying so. On a developer machine,
  `KYUBI_SKIP_DOCKER_TESTS=1` skips them explicitly and prints a warning.
  In CI the job fails at its first step if the variable is set, so the
  Docker tests always run there.
- **A service-recording TCP proxy** sits between the connector and
  `opc-plc` in the tests:
  - **Network cuts:** it can cut and refuse connections, which drives the
    `ReactivatedSession` path (finding 4).
  - **Read-only proof:** with security `None`, it decodes the type id at
    the start of every request (the binary encoding id of `ReadRequest`,
    `WriteRequest`, `CallRequest`, ...). The read-only test asserts that
    every request it saw is on the allowlist. That proves it at the
    protocol level, independent of the server. From M2 step 11 the proxy
    can also decrypt a SignAndEncrypt channel, and the proof runs in both
    modes ("As built (M2 step 11)" below).
  - **Unchanged values:** the test also checks that `opc-plc`'s writable
    nodes still hold their values.
- **Server restarts** (`docker restart`) drive the `NewSession` path.
- **Namespace change:** the rule that the library must not recreate
  subscriptions (finding 3) is tested where it is decided. The resolution
  of `nsu=` addresses against a `NamespaceArray` is a pure function with
  unit tests, including a shifted array. End to end, a restart must
  re-resolve, which is checked through the proxy's request log. If
  `opc-plc`'s user-defined nodes file can add a namespace ahead of ours,
  a full namespace-shift test is added too.
- **Security tests** use `opc-plc`'s own certificate. First connect: the
  certificate is rejected into `pki/rejected/` and the alarm is raised.
  The test then moves it to `pki/trusted/`, as an operator would, and the
  next connect succeeds with `SignAndEncrypt`. Client key pairs are
  generated per test (as built in step 10). The RSA crates are built with
  `opt-level = 3` in the dev profile, because key generation is slow in
  debug builds (finding 10).
- **As built (M2 step 6):**
  - **The helper** is `tests/support/opc_plc.rs`. It pins `opc-plc`
    v2.12.48 by its multi-arch digest and starts it with
    `--unsecuretransport` (the `None` endpoint the read-only proof needs)
    and `--autoaccept`. Docker picks a free host port on 127.0.0.1. The
    helper waits for the log line `PLC simulation started`.
  - **Containers never outlive the test process.** A reaper shell is
    started before the container. It ignores Ctrl-C and hang-ups and waits
    for its stdin, which the test process holds open. When the process
    ends, however it ends (including `kill -9`), the reaper removes every
    container labelled with that run's id. Rust statics are never dropped,
    so a destructor could not do this.
- **As built (after M2 step 9): one shared container, fewer nodes.**
  - **Shared across binaries.** The shared container belongs to the test
    binary's parent process (`cargo test`). The first binary that needs it
    runs it under the name `kyubi-opc-plc-<parent pid>`; Docker refuses
    a second container of that name, so the others find it by name and
    wait until it is ready. Before the container, the creating binary
    starts a watcher shell that outlives it, ignores Ctrl-C and hang-ups,
    and removes the container once the parent is gone (checked every
    second). Its run label starts with the parent's pid, so if the watcher
    is killed too, the next run removes it as an orphan. Tests that
    restart or pause the server (`reconnect.rs`) keep a private container
    with the per-process reaper above.
  - **Only the nodes the tests need:** slow, GUID and ByteString nodes and
    the dip, spike and trend anomalies are switched off; one fast node
    (FastUInt1) stays for the slow-consumer test. `Telemetry/Basic` and
    `ReferenceTest` cannot be switched off and are what the tests use.
  - **Effect here** (macOS, Docker Desktop, where a container is ready in
    about 1 s): the gate went from about 32.4 s to about 29.5 s (three
    runs each). Trimming the nodes saved little here (memory about the
    same, 165 to 175 MiB); starting one container instead of four is most
    of it. Most of what is left is the tests' own waiting: `reconnect.rs`
    about 10 s and `subscribe.rs` about 7 s.
  - **The proxy** is `tests/support/proxy.rs`. It forwards bytes
    unchanged and frames the client's stream into chunks. For the first
    chunk of each message it records the type, named through the library's
    `ObjectId` table. Unknown type ids and undecodable chunks are recorded
    too, and fail the allowlist. Cutting and refusing connections come with
    the reconnect tests.
  - **The first real test** (`tests/opc_plc.rs`) runs connect, `Read`
    of the namespace array, `Browse` of the Objects folder, and close,
    through the proxy. Seen on the wire: `GetEndpoints` on its own
    channel, then `CreateSession`, `ActivateSession`, two `Read`s (one is
    the library's own namespace read), `Browse`, `CloseSession`. It also
    asserts that no ERROR was logged. That covers the `None`-mode filter
    end to end. Without the filter, the test sees six library ERRORs.
- **As built (M2 step 11): the read-only proof** (`tests/read_only.rs`)
  runs the connector's whole lifecycle twice, with security `None` and
  with SignAndEncrypt (the strongest policy, `Aes256_Sha256_RsaPss`), each
  against its own container: browse (its own session), connect and
  subscribe, a 3.5 s network cut through the proxy, `docker restart`, and
  shutdown.
  - **Every request is on the allowlist** (`tests/support/allowlist.rs`,
    shared with `tests/opc_plc.rs`); none of `Write`, `Call`,
    `HistoryUpdate`, `AddNodes`, `AddReferences`, `DeleteNodes` or
    `DeleteReferences` is seen; unknown types and undecodable chunks fail.
    The lifecycle must also have used what it should (`GetEndpoints`,
    `Read`, `Browse`, `CreateSubscription`, `CreateMonitoredItems`,
    `Publish`, `CloseSession`, at least three `CreateSession`s and four
    `ActivateSession`s), so the proxy demonstrably saw all of it.
  - **SignAndEncrypt is read too, not assumed to match `None`.** The
    container gets a key pair made by the test, so the proxy can decrypt:
    with the server's key it decrypts the client's `OpenSecureChannel`
    (the client nonce), with the client's key the server's response (the
    server nonce and token), and from both it derives the channel's
    symmetric keys, all with async-opcua's own `SecureChannel`. The test
    asserts that every session request came from a SignAndEncrypt
    channel, and that the only plain channels are one per
    `GetEndpoints`.
  - **`opc-plc` takes the key pair from its own store**, mounted at
    `/app/pki/own` as `certs/OpcPlc [<thumbprint>].der` and
    `private/OpcPlc [<thumbprint>].pem` (PKCS#8). The certificate must
    name the container's host name (`--hostname`), and the application
    URI is `urn:OpcPlc:<host name>`. `--applicationcertbase64` with
    `--privatekeybase64` does not work in v2.12.48: the certificate lands
    in the trusted peer store and the server makes its own, or it fails
    to start. `opc-plc` runs as uid 1654, so on Linux the mounted folder
    is opened to everyone (a test key).
  - **Writable nodes hold their values.** Four static reference nodes
    (`Scalar_Static_Boolean`, `_Int32`, `_Double`, `_String`), checked to
    be writable through their `AccessLevel`, are read directly (not
    through the proxy) before the lifecycle, before the restart, after it,
    and after shutdown; the restart resets them, so each half is compared
    with its own start. StepUp, writable too, counts on its own: its
    readings never go down, before the restart or after it.
  - Both runs take about 18 s together, in parallel.
- **As built (M2 step 12): the milestone test**
  (`kyubi-bin/tests/milestone.rs`; only the composition root may depend
  on both the connectors and the WAL). `opc-plc` → `OpcUaConnector` →
  `WalWriter<Sealing>`, through the recording proxy, with StepUp and
  RandomSignedInt32. Each event is appended, sealed and synced before the
  next is taken. The network is cut once for 3.5 s.
  - **Sealed, with gaps:** each channel has readings before the cut, a
    `Disconnected` gap detected during it, and readings after it; no
    alarm is raised.
  - **Replay verifies:** the log is closed and opened again (recovery
    runs); replay from the first id returns exactly the records stored,
    in order, and the chain verifies from genesis to the head the writer
    published.
  - **The test reuses the connector crate's test support** through
    `#[path]`, so `kyubi-bin` has those crates as dev-dependencies
    only; the architecture test counts normal dependencies.
  - **The reconnect delay, explained.** Traced with every async-opcua
    target (five runs of the reconnect test): during the cut, the library
    retries at our backoff, 0.2, 0.4, 0.8, then 1 s apart; the proxy
    accepts and drops each attempt, which fails 0.1 s to 0.4 s later
    waiting for the server's `ACK`. The first attempt after the restore
    comes up to the largest backoff plus jitter after the last failure.
    The session was reactivated 0.44 s to 1.24 s after the restore, and
    3.9 s to 4.8 s after the cut began: that is the "about 5 s". The
    milestone test measures from the restore until every channel has a
    new reading (0.3 s to 1.5 s in five runs on macOS) and asserts at
    most 3 s.
  - **A cut that drops packets** instead of refusing is covered from M2
    step 13 (below).
- **As built (M2 step 13): packets dropped silently.**
  - **The defect it found.** The proxy gained a black-hole mode
    (`black_hole()`): open connections stay open and forward nothing,
    either way, and new ones are accepted and forward nothing, ever; after
    `restore()` only new connections go through. Against it the connector
    never recovered: the library does not notice a connection that stays
    open but carries nothing, the stall watchdog recorded Silence gaps and
    then re-created the subscription on the dead session, timing out
    every 10 s, forever. Neither the TCP connect nor the library's wait
    for the server's `Acknowledge` had any time limit either.
  - **The fix.** If the session does not answer creating a subscription
    within `timeouts.connect_ms` (no answer at all, not a refusal), it is
    taken as dead: the connector drops it without closing (closing could
    not reach the server), records `Disconnected` gaps from each channel's
    last reading, and builds a new session with backoff. Each connect
    attempt (TCP and `Hello`/`Acknowledge`) is bounded by
    `timeouts.connect_ms` in the connection source (`transport.rs`), so an
    attempt swallowed by the network is given up.
  - **`connect_ms` defaults to 10 s** (was 30 s): it bounds how long a
    swallowed attempt delays the next one, and how long a dead session
    goes unnoticed. `session_ms` and `close_ms` stay 30 s.
  - **How long a dead session goes unnoticed:** two stall windows (Silence
    gaps meanwhile), then deleting the old subscription (up to
    `close_ms`) and creating the new one (up to `connect_ms`). With the
    defaults and a 1 s publishing interval, about a minute; the gaps say
    so throughout.
  - **The test** (`silently_dropped_packets_are_gaps_then_a_new_session`):
    15 s dark, with `connect_ms` 3 s and `close_ms` 2 s, so the session is
    replaced while still dark and the first new attempt is swallowed and
    times out. Checked: Silence gaps, then `Disconnected` gaps, all from
    each channel's last reading; a second `CreateSession`; every channel
    reads again within `connect_ms` + 4 s of the restore (2.7 s to 2.9 s
    in four runs).
  - **Not tested directly:** the per-attempt bound inside the library's
    reconnect (as opposed to `GetEndpoints`, which the test hits). It
    needs a black hole that opens exactly between `GetEndpoints` and the
    session's own connect.
- **Milestone mutation checks (M2 step 13, once, reverted).**
  - The session wrapper made to send a `Write` (to a node that does not
    exist, on each namespace read): both read-only runs failed, `None` and
    SignAndEncrypt, with `forbidden requests: [WriteRequest, ...]`; clippy
    refused it as a disallowed method too.
  - Gap emission broken (the driver's `gaps` returning without emitting,
    except `Overflow`): 6 of the 8 reconnect tests failed (cut, restart,
    stall, watchdog, shutdown while down, black hole). The two that pass
    check no gaps by design: the server-ended subscription, and a clean
    shutdown, which asserts there are none.
- **Prosys Simulation Server is optional and manual.** The milestone test
  has a variant for it, `#[ignore]`d and never required: with `PROSYS_URL`
  set (for example `opc.tcp://localhost:53530/OPCUA/SimulationServer`),
  the ignored milestone rehearsal runs it (it has since been renamed; the OPC UA rehearsals live in `crates/kyubi-connectors/tests/it/`)
  through the proxy against the default simulation nodes Counter and
  Random, with security `None`. Without `PROSYS_URL` it prints a note and
  returns. Not yet run against a real Prosys server.
- The async-opcua `server` feature is not used.

## Consequences

- Readings carry the source's own quality and timestamp. Outages, overflows
  and stalls appear in the log as gaps, never as silence.
- The connector depends on two workarounds tied to async-opcua 0.19.0. The
  exact pin and the reconnect tests guard them; the bug report should let
  us drop the publish trigger later.
- About 200 more crates in the build; the M4b audit gate must cover them.
- Trust is per exact certificate. A site that relies on a CA must still put
  each server certificate in `pki/trusted/`.
- `clippy.toml` gains disallowed paths that only matter in the connector
  crate.
- Running the tests needs Docker, locally and in CI.
- The RSA timing advisory is accepted with conditions, not fixed (see
  Security).

## Alternatives considered

- **The library's subscription recreation.** Wrong nodes after a namespace
  change (finding 3).
- **Polling with `Read`.** Misses changes between polls and loads the
  server; subscriptions report every change with the source's timestamp.
- **open62541 now.** Mature, with maintained Rust bindings, but adds a C
  toolchain to every build. Kept as plan B (see Library).
- **The Python sidecar with `asyncua`** (ADR 0005). Kept for servers this
  connector cannot handle, not as the default.

## Open questions

1. **Channel-level alarms** (type change, unknown namespace) are added in
   M4, when alarms are wired into the pipeline. M2 logs and counts them.
   The device-level alarm for a rejected server certificate is in M2.
2. **Finding 4 upstream.** The issue is drafted in
   `docs/upstream/async-opcua-issue.md`, reproduced on macOS and Linux; the
   project owner files it. When a fixed release appears, remove the workaround
   and rerun the reconnect tests.
3. ~~**The 5 s reconnect delay** after a network cut~~. Closed in M2
   step 12: measured from the start of the cut, not from the restore; the
   reconnect comes within the backoff ("As built (M2 step 12)").
