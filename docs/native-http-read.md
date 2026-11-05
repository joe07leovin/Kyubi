# Native HTTP read transport

`kyubi-ingest-json::http_read` provides the Rust-owned GET primitive for
generic endpoints and vendor-plugin read plans. It is not yet the active
TUI business runner. The Python compatibility runner and its existing
outboxes/checkpoints remain in place.

Trusted deployment configuration supplies the base API directory, fixed
headers, certificate trust, timeout, byte budgets and per-instance capacity.
Plugins supply separate path segments and query pairs, never an origin or
credentials. The transport rechecks manually constructed plans, confines
requests beneath the configured directory, and limits encoded target size
before allocating oversized escaped components.

HTTPS verifies certificates and server identity using platform roots or an
explicit nonempty PEM trust bundle with no platform fallback. Clear HTTP
requires explicit opt-in and a numeric loopback address. `localhost` is not
accepted for this exception; compatibility profiles using that spelling need
review before migration. Invalid trust material fails during construction.

The client performs one GET without automatic retries, redirects, proxies,
cookies or decompression. TLS key logging is disabled. Framing/routing headers
cannot be supplied through fixed headers. Error messages omit source URLs,
headers and bodies. Status and bounded response metadata remain available to
future host retry/authentication policy. Entity bytes reach the decoder without
text conversion or JSON reserialization. Unsupported content encoding fails.

Admission has no waiting queue. Cancellation releases capacity. A total async
deadline covers request and body acquisition; response body and retained header
bytes have separate budgets. These are application retention limits, not a
hard bound on all TLS/parser allocations or process RSS. Blocking platform
operations and deployment soak behavior still need qualification.

## Verification and remaining integration

Windows fixtures exercise target confinement, encoded components, unchanged
bytes, metadata, status handling, no redirect/retry, body/header limits,
timeouts, capacity and cancellation. TLS fixtures reject unknown roots and
wrong hostnames, and accept explicitly trusted matching certificates.
`KYUBI_TEST_PLUGIN_PYTHON` selects the Python interpreter for TLS and real
openMAINT plugin tests; without it those process cases return without running.
The scoped gate sets it explicitly.

A native GET followed by the real pure openMAINT decoder matches the legacy
submission bytes, identity hashes, profile attribution and cursor using local
fixtures. Proxy traps and an SSLKEYLOGFILE check cover accidental environment
inheritance. Fixture keys are public test material; no OS trust is installed.

Next compose secret provisioning, source activation, scheduling and explicit
retry policy with durable delivery/checkpoints. Prove pending outbox migration
before switching the TUI. Align HTTP response budgets with plugin frame budgets:
hexadecimal body/profile encoding increases RPC size, and rejection must never
advance a checkpoint. Live source behavior, Raspberry Pi execution and sustained
resource/security qualification remain separate gates. Mutations continue to
belong to the audited command path.
