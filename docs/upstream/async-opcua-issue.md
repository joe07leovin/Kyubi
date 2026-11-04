<!-- Draft for the project owner to file at https://github.com/freeopcua/async-opcua/issues; see ADR 0008, finding 4. -->

**Title:** Client: publishing never resumes after a session is reactivated (ReactivatedSession)

**Version:** async-opcua 0.19.0 (client), Rust 1.99.1. Reproduced on macOS
(Apple silicon) and on Linux (kernel 6.10, aarch64, in the official
`rust:1.99.1` Docker image).

### What happens

After the TCP connection drops and the client reconnects with
`SessionConnectMode::ReactivatedSession`, no more `Publish` requests are
sent. Subscriptions stay alive on the server, but data change callbacks
never fire again. The session event loop still reports
`SessionActivity::KeepAliveSucceeded` every keep-alive interval, so from
the outside the session looks healthy.

This happens with `recreate_subscriptions` set to either `true` or
`false`. With a reactivated session, nothing needs to be transferred or
recreated, so neither setting creates a subscription.

### Expected

Publishing resumes after reconnect, and values the server queued during
the outage are delivered.

### Cause (as far as I can tell)

On reconnect, `SessionEventLoop` builds a new `SubscriptionEventLoop`
(`session/event_loop.rs`, around line 277). Its state starts with
`no_active_subscription: true`
(`session/services/subscriptions/event_loop_state.rs`, line 83). On an
internal tick, a publish is sent only if `!no_active_subscription` (line
160). The flag is cleared only by an external trigger (line 156) or by a
publish response (line 197). Trigger: `create_subscription` sends one, but
a reactivated session creates no subscription. Response: there is none,
because no publish request is sent. So the loop never starts publishing.

After a `NewSession` with `recreate_subscriptions(true)`, recreating the
subscriptions sends the trigger, which is probably why this path works.

### Workaround

Calling `session.trigger_publish_now()` when the event loop yields
`SessionPollResult::Reconnected(SessionConnectMode::ReactivatedSession(_))`
restarts publishing at once. Values queued on the server arrive as
expected.

### Reproduction

An async-opcua server with one variable updated every 200 ms. The client
connects through a small TCP proxy, using `connect_to_endpoint_directly`
so it does not bypass the proxy. The proxy cuts all connections, refuses
new ones for 1.5 s, then accepts again.

Client settings: `session_retry_limit(-1)`, `session_retry_initial(200 ms)`,
`session_retry_max(1 s)`, `keep_alive_interval(500 ms)`; one subscription
(100 ms publishing interval) with one monitored item.

Observed event sequence (the same on macOS and Linux):

```
event ConnectionLost(BadCommunicationError)
event BeginConnect
event ReconnectFailed(BadConnectionClosed)      (x4, while the proxy refuses)
event Reconnected(ReactivatedSession(ns=1;i=1))
event SessionActivity(KeepAliveSucceeded)       (every 500 ms from here on)
-- no Subscription(Publish) events and no data change callbacks after this point
```

Counted on Linux over the 2.5 s after reconnect: 5 successful keep-alives,
0 publish responses, 0 data changes. The variable kept changing on the
server every 200 ms.

With `trigger_publish_now()` called on `Reconnected(ReactivatedSession(_))`:

```
event Reconnected(ReactivatedSession(ns=1;i=1))
dv ns=2;s=Level value=Double(17.0) status=0x00000080   (overflow bit: queue size 1)
dv ns=2;s=Level value=Double(18.0) status=0x00000000
... (continues every 200 ms)
```

I can share the full reproduction program (about 200 lines, async-opcua
server, client and proxy in one binary) if that helps.

### Suggested fix

Send the publish trigger, or start the new loop with
`no_active_subscription` set from whether the session still has
subscriptions, whenever the session reconnects with `ReactivatedSession`.
