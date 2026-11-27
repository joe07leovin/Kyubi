# Keep site work running without a browser server

The site backend is like a workshop; the browser server is its reception desk. Closing the
desk does not stop the workshop. When this installed build carries the screen role, `kyubi
run` registers a separate backend service for documents, trends, read sides and learning.
HTTP attaches to those existing ports; it cannot create another backend writer.

## Try the disposable walk on the build machine

```text
cargo test --locked -p kyubi-role-screen --lib backend_lifecycle
```

The fixtures use temporary sites, their own data keys and a loopback HTTP server. They feed
identical logbook documents and sealed readings with HTTP disabled, serving, and restarted.
The middle restart phase has no HTTP server at all. Expect these tests to pass:

- `normal_role_registers_a_backend_even_when_http_is_disabled`
- `http_never_creates_a_backend_and_duplicate_or_cross_site_ownership_refuses`
- `identical_durable_stream_and_learning_with_http_off_on_and_restarted`

The last case reads the sealed document log independently after its writer closes, compares
canonical records byte for byte and compares the learned range. A cleanup timeout is a
failure, never proof that the writer closed. No production files or services are used.
The lane runs only its scoped formatting, Clippy, changed-crate tests and architecture guard
locally under the coord rules. Submit wider affected and platform checks through the mini
queue; do not start checks on the mini by SSH.

## On a configured site

Keep `enabled = false` in `front-door.toml` beside the site's channel configuration to run
without a browser listener. With the role installed, the backend still follows sealed input
and reads documents from the existing `documents/` folders. Its cadence and budgets remain
in the existing site settings; this change adds no operating limit. Documents still require
the site's data keys and keep their existing approval/evidence rules.

`enabled = true` permits the configured local, authenticated HTTP service to attach. An
occupied HTTP address stops that HTTP service; it does not replace the backend. Stopping or
restarting HTTP alone keeps the same backend ports and document writer. Stopping the whole
runtime stops both services. A stopped backend refuses new attachments; existing borrowers
keep its ownership reserved until they release their ports. Restart is refused while those
borrowers remain; after release and writer closure it succeeds. A second backend or an
attachment for another site is refused.
An invalid present configuration still refuses normal startup.

This separates service lifetime, not install profiles: builds without the screen role do
not gain document/learning capability here. A separate headless packaging profile remains
possible later. No new engine or protocol implementation, AI execution or UI layout is added.
