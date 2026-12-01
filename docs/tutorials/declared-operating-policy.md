# Declare operating policy and credential use

A budget is like a valve setting: it belongs to the site policy, not a hidden number in the
program. A credential's purpose is its labelled job, not a guess from the label's spelling.

## Try the disposable checks on the build machine

```text
cargo test --locked -p kyubi-gateway dispatch_
cargo test --locked -p kyubi-gateway global_dispatch_setting
cargo test --locked -p kyubi-documents seal_queue
cargo test --locked -p kyubi-role-screen queue_policy_tests
cargo test --locked -p kyubi-sql-sink --test main -- credential_metadata::
```

Expect each matching test to pass. The gateway fixture chooses a different global rate and
proves the next attempt refuses; each target's separate ceiling still holds. The document
fixture fills a smaller queue, observes backpressure, drains it in order and observes a
closed receiver as failure. Neither fixture writes to a real target. The credential fixture
changes field names while keeping purpose/bounds, then rejects missing, unknown, duplicate,
non-reference, zero-bound and malformed declarations before any connection.

These commands run through the coord mini queue in this lane, not on the laptop or by SSH.

## Where the settings live

- The existing host policy owns `gateway.dispatch_per_s` (dispatch attempts per second,
  positive, at most the host admission capacity, captured on gateway restart). The shipped
  default remains 10; individual point limits continue to apply.
- The document settings beside the site's configuration own `seal_queue` (pending seal
  requests, positive, at most the host admission capacity at startup, captured on document
  service restart). The shipped default remains 16. Missing/zero settings refuse; export
  a fresh development configuration rather than silently selecting an old hidden value.
- Each native SQL-family package carries `credentials.toml`, for example:

```toml
[[credentials]]
field = "company_login"
purpose = "username"
value_max_bytes = 4096
```

The field must be a declared Reference field, exactly once. Purpose is explicitly `username`,
`password` or `token`; the bound controls the resolved value, separately from the reference
text's bound. This file contains declarations, never passwords or token values. Packages with
no Reference fields declare `credentials = []`. Data-only profiles inherit their base
requirements or supply a complete `credentials` override when changing reference fields.
An invalid override refuses profile capture/manifest generation before connection. Installed
package changes use the existing review, inventory and activation path.

The updater's former fixed polling loop is removed by the separate bounded concurrent-probe
change; it has no replacement polling knob. Until that change is merged and checked together,
this branch alone does not close the updater part of the audit. None of these controls grants
write permission, bypasses approval/readback or certifies plant throughput.
