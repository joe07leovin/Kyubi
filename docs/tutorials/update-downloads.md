# Bounded update downloads

An update download is like a timed delivery: accepting a small parcel does not mean waiting
forever for it. Kyubi captures separate connect, idle and total budgets before fetching a
release. Download failure leaves the installed version and site data unchanged.

## Try it on a build machine

From this checkout, run the disposable loopback fixture through the real command:

```text
cargo test --locked -p kyubi-bin --test main -- update_download::
```

It copies Kyubi into its own temporary program folder and starts a local server that accepts
TLS but never completes the handshake. The fixture runs `kyubi update apply --config ...`,
checks that the download expires, and verifies the installed program and site-data sentinel
are unchanged. No service is restarted, no certificate is trusted and no real data is used.
Expect:

```text
running 1 test
test stalled_https_download_never_switches_the_installed_program_or_touches_site_data ... ok
```

For the other network and disk faults, `cargo test --locked -p kyubi-host --lib download`
checks missing headers, a stalled body, legal-size drips, bad signatures, byte caps and a
blocked storage worker. It also checks a successful signed download and bounded write slices.
For this lane, these commands run through the coord queue on the mini, never on the laptop.

## Configure your delivery window

`update.toml` beside the installed program owns the policy; shipped defaults are:

```toml
[fetch]
connect_ms = 10000
idle_ms = 30000
total_ms = 300000
buffer_bytes = 65536
storage_queue = 1
```

All values are positive. Connect must fit inside idle, and idle inside total. Idle measures
waiting for headers or the next network chunk. Total spans all three files, signature checking,
queued writes and file syncs; it never resets on progress. File work runs on one owned worker,
with its queue and write-buffer bounds captured from these settings. A new command captures a
new policy; an old installed settings file inherits only this newly introduced fetch block.

## When a source or disk stalls

A download reports `fetch idle time budget exceeded` or `fetch total time budget exceeded`;
a TLS connect expiry reports a timed-out request. Network errors omit URL credentials and HTTP error bodies. Nothing from the manifest is used to request a program until its
signature verifies. A byte cap or invalid signature refuses the download before installation.

Cancellation requests cleanup. An OS file operation cannot always be interrupted: its worker
keeps the existing download lease until the operation and cleanup finish, and another download
cannot remove its files meanwhile. The error distinguishes cleanup requested from completed.
The caller retains that lease while it checks/stages a successful download; dropping it
releases temporary files. These are download budgets, separate from the new-version health
window and rollback behavior described in [Updating Kyubi](self-update.md).
