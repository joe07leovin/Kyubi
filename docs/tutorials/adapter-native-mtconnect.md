# Machine observations over HTTP

Like reading a machine’s public status board, this source collects values without controlling the equipment. HTTP GET probe/current/sample. Browse uses probe DataItem IDs. Current seeds the snapshot; sample follows the global sequence. An instance change, expired cursor or sequence gap reports loss. XML DTDs and unsupported structured observations fail explicitly.

From the repository root, with the pinned Rust toolchain and Python 3.11 or later:

```sh
export CARGO_INCREMENTAL=0
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
cargo build --locked -p native-mtconnect
python3 crates/kyubi-plant-source/tests/probe.py connectors/native-mtconnect/smoke.toml
```

The probe starts and owns an independent loopback peer, opens the native process, browses and reads the selected points, then injects a corrupt reply or event gap. It prints:

```text
PASS: real protocol reads, Browse, peer evidence, original clocks/flags and explicit loss
```

An unexpected response, missing loss report or wrong point set fails the command with an assertion. Against a disconnected real endpoint, opening or polling reports failure rather than invented data. Stop collection before changing endpoints.

Native timestamps, sequence numbers, attributes and text survive in JSON. RFC3339 timestamps populate source time. UNAVAILABLE is bad quality; native quality attributes remain available.

Assets, commands, authentication configuration, streaming multipart responses, DataSets/Tables and other schema versions are not implemented. The advertised version is the observed XML schema, not agent firmware.

The second smoke case uses the digest-pinned official MTConnect agent with an owned SHDR producer. See the connector README and smoke.toml for the declared limits and host smoke cases.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.

To check that stopping the real agent fixture actually breaks the source endpoint
and that the same-address restart works:

```powershell
& $python crates/kyubi-plant-source/tests/restart_probe.py connectors/native-mtconnect/smoke.toml --case native-mtconnect-server
```

Expect `real native read, fixture-tree kill causes loss, same-owner/address
restart recovers`. The source-facing listener belongs to the killed fixture,
while a labelled survivor container is retired on the next start. This catches
the earlier case where the agent kept answering throughout the outage. On trusted
local disk, the restored `native-mtconnect-server` smoke declaration additionally
checks the host's sealed gaps/recovery on short and deep paths.
