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
