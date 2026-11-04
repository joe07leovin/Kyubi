# Shared Python connector infrastructure

This package is a development SDK, not an enabled Selvedge CMMS service. It has
no third-party runtime dependencies and targets Python 3.11+. No Docker needed.

```sh
# From the repository root; no installation required for development.
PYTHONPATH=connectors/python python3 -m unittest discover -s connectors/python/tests -v
```

`config.py` validates bounded version-1 JSON profiles and resolves environment
secret references separately. A plugin name is a registry key, never executable
config or a module path. Configuration digests exclude secret values. The outbox binds scope/instance to durable recovery state. The host still needs
to implement automatic activation/audit.

```json
{
  "version": 1,
  "scope": "plant-a",
  "instance": "cmms-1",
  "plugin": "fixture_cmms",
  "base_url": "https://example.invalid/api/",
  "resources": ["work_orders"],
  "poll_seconds": 30,
  "bearer_env": "SELVEDGE_CMMS_TOKEN",
  "limits": {"timeout_s": 5, "response_bytes": 1048576, "attempts": 3}
}
```

This example deliberately does not connect to a real service. `fixture_cmms` is
not a production plugin or automatically loaded by the configuration parser.

`http.py` supplies one reusable connection per worker, verified HTTPS, explicit
loopback-only HTTP opt-in, bounded GET retries, Retry-After handling, body and
request-target bounds, cancellation checks and redacted failures. Cross-origin
links and **all redirects** are rejected before forwarding credentials. 401/403,
other non-success statuses and malformed/schema responses are not retried.
Authentication currently supports injected headers and environment-referenced
bearer credentials. Vendor session renewal is future strategy work.

Each attempt permits a connect timeout followed by a whole request deadline;
retry sleeps are separately capped. For default settings, the socket-operation
budget is at most `attempts * (2 * timeout_s) + (attempts - 1) * retry_delay_s`
(34 seconds). System hostname resolution is outside Python's socket timeout;
this is not a hard process shutdown bound. A production supervisor must enforce
its own worker deadline. Retry waits cancel immediately; in-flight I/O finishes
within the request deadline after connection. Successful pooling keeps instance
ownership local; this reader is not shared concurrently between worker threads.

`runtime.py` injects this reader into a narrow plugin page port. It yields one
page at a time (500 entities maximum) and caps traversal at 100 pages by default
(1000 maximum), refusing repeated continuation tokens. Empty successful pages
are valid idle observations. The read-only `poll_pages` helper never persists a cursor. Its durable
`poll_to_outbox` counterpart uses the shared outbox and verified ingress receipts
before checkpointing. The page token is not an acknowledgement.

The two plugins under `tests/fixture_plugins.py` deliberately have incompatible
schemas and pagination. They are synthetic fixtures, not openMAINT or an ERP
product. Tests exercise actual loopback HTTP, credentials, pagination ordering,
429/503, malformed/oversized responses, cross-origin refusal, cancellation, hung
headers, slow response bodies, page limits and isolation after a failed instance.

Durable outbox/checkpoint coordination, local single-owner enforcement and
Rust sync-before-ACK ingress are now implemented as described below. Next is a
real documented vendor API. Nothing here publishes MQTT,
changes ontology, authorizes commands or writes to a PLC/business system.

## Durable delivery

`outbox.py`, `ingress.py` and `runtime.poll_to_outbox` now implement bounded
full-page retention and authenticated local delivery. Pending bytes are recovered
before polling again; the checkpoint moves only after all receipts persist.
See [durable-ingress guide](../../docs/business-durable-ingress.md) for the
existing `run` flag, exact limits, local ownership and crash rehearsal. Earlier
read-only primitives remain available separately; vendor plugins still own entity
encoding and source revision/cursor semantics. No real vendor or scheduled daemon
is installed by this package.
