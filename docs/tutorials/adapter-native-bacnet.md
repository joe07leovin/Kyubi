# BACnet building values

Like checking labels on a building’s control panel, this source collects values without controlling the equipment. Local unicast BACnet/IP Who-Is/I-Am and unsegmented ReadProperty/ReadPropertyMultiple. Addresses are object-type:instance:property. Browse reads Device Object_List; the selected service can be single or multiple. Reply identity, invoke ID and primitive encodings are validated.

From the repository root, with the pinned Rust toolchain and Python 3.11 or later:

```sh
export CARGO_INCREMENTAL=0
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
cargo build --locked -p native-bacnet
python3 crates/kyubi-plant-source/tests/probe.py connectors/native-bacnet/smoke.toml
```

The probe starts and owns an independent loopback peer, opens the native process, browses and reads the selected points, then injects a corrupt reply or event gap. It prints:

```text
PASS: real protocol reads, Browse, peer evidence, original clocks/flags and explicit loss
```

An unexpected response, missing loss report or wrong point set fails the command with an assertion. Against a disconnected real endpoint, opening or polling reports failure rather than invented data. Stop collection before changing endpoints.

Raw application bytes and status flags are retained. Fault/out-of-service is bad; overridden is uncertain. No timestamp is invented for Present_Value. Missing optional status flags remain unknown.

COV, segmentation, BBMD, routed networks, discovery broadcasts, writes, commands and alarm acknowledgement are not implemented. Only primitive application values and selected Present_Value objects are exposed.

Loopback only: no independently verified permissive-licence outstation image was selected. No GPL BACnet stack is included. See the connector README and smoke.toml for the declared limits and host smoke cases.

## Change family facts without a Rust edit

The adapter-owned [data file](../../connectors/native-bacnet/objects.toml) is the
reviewed fact table, with its public source. Object-type codes and names are data. The named analog_input alias and numeric type 0 identify the same object.
The shipped data reproduces the existing bytes. After editing reviewed data,
rebuild and qualify the package; no engine edit or new vendor crate is needed.
A genuinely different wire primitive still needs an explicit generic capability.

With the same PowerShell `$python` and checkout as above:

```powershell
& $python tools/build_setup.py -- cargo test --locked -p native-bacnet --lib object_aliases_and_discovery
```

Expect the extension test to report `ok`. Invalid/duplicate facts are refused,
with no successful truncated reading or write. The ordinary simulator/probe steps
above remain unchanged. These are protocol/data tests, not equipment qualification.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.
