# Read values from a JSON endpoint

Like looking through a window, a poll is a snapshot of values currently present at
the remote endpoint, not a complete event history. The source sends GET only and
maps declared JSON pointers without guessing or changing values. A failed request
is visible as source loss; it does not become an empty successful poll.

In Windows PowerShell at the checkout, with Python 3.11+ at your installed path:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-http-json
& $python tools/build_setup.py -- python crates/kyubi-poll-source/tests/probe.py connectors/native-rest-in/smoke.toml --case native-rest-in
& $python tools/build_setup.py -- cargo test --locked -p native-http-json --test conformance a_new_signal_profile
```

Expect PASS from the process probe and an `ok` profile test. The local fixture returns
`/value` with its `/time_ms` source clock. No secret or variable is needed. A real
endpoint uses HTTPS and credential references resolved by the host; plaintext is
limited to explicitly enabled numeric loopback fixtures.

This folder is a profile of the generic HTTP JSON executable. Its setup, policy,
versions, rating, credential purposes and headers are in `profile.toml`. Copy/edit
that data file for another signal profile; a new crate is unnecessary. Headers can
use a declared `credential:<field>` reference, Bearer prefix or Basic pair, through
the same authorization and fixed-origin transport used by record profiles. The old
executable is only a compatibility launcher.

The profile packaging command is `native-http-json --profile <file> --package
<new-directory> <artifact-name> <sha256> <bytes>` using that executable's actual
fingerprint and size. It captures both executable and exact profile bytes. The
normal package review/install path verifies the inventory; runtime reads the captured
profile beside the executable, so later edits of the original do not alter it.

Configure endpoint/resource, selected `paths` as a JSON pointer array and optional
`timestamp`. Unknown pointers, wrong time types, invalid JSON, oversized bodies,
HTTP errors, TLS failures and timeouts refuse the poll with their fixed cause; no
unconfirmed result is accepted. Full installed host tests require trusted WAL storage.
The common reader is `kyubi-http-json-reader`; the business lane can retain its own
collection CLI and use the same library rather than another reader implementation.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
