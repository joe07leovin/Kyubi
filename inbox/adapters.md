# adapters inbox

## 2026-11-25 22:01 PUSHED adapters/grpc 4a83c1f0
- Reads runtime protobuf files or reflection, maps unary and server streams, and delivers gateway-approved unary writes.
- Includes an installed contract fixture, load and malformed-protobuf tests, and a sample profile.
- AFFECTED RUN PASSED: base origin/main, 124 crates, head 4a83c1f0
- Windows and Linux x86-64 cargo check passed.

## 2026-11-25 22:01 PUSHED adapters/websocket 03edf86b
- Subscribes and sends JSON or binary frames with heartbeat, reconnect, resubscribe and change detection.
- The installed contract and focused macOS tests passed. Windows and Linux x86-64 cargo check passed.
- queued on the mini
- Full check was already running at coordination handover.

## 2026-11-25 22:01 PUSHED adapters/graphql f666e995
- Runs queries and approved mutations over the HTTP core and subscriptions over shared WebSocket framing.
- Includes variable templates, profile paging, a sample and installed qualification.
- queued on the mini
- Stacks on adapters/websocket. The installed contract and focused macOS tests passed. Windows and Linux x86-64 cargo check passed.

## 2026-11-25 22:12 BLOCKED adapters/graphql f666e995
- Queued on the mini. The adapters outbox has no result and the default ~/checkq directory is absent. All three adapter refs are present in ~/kyubi.git.
- GraphQL is first in this lane’s queue. gRPC already has a passing affected run and WebSocket was running before the queue handover.
