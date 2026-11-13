# Mitsubishi memory readings

Like reading numbered drawers without changing their contents, this source collects values without controlling the equipment. 3E binary TCP batch-read command 0401 only: D decimal word addresses and M decimal bit addresses. Addresses are D:100 or M:7. Replies must match the fixed local route, length and successful end code. Browse lists the configured addresses because this memory protocol cannot enumerate symbolic points.

From the repository root, with the pinned Rust toolchain and Python 3.11 or later:

```sh
export CARGO_INCREMENTAL=0
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
cargo build --locked -p native-melsec-mc
python3 crates/kyubi-plant-source/tests/probe.py connectors/native-melsec-mc/smoke.toml
```

The probe starts and owns an independent loopback peer, opens the native process, browses and reads the selected points, then injects a corrupt reply or event gap. It prints:

```text
PASS: real protocol reads, Browse, peer evidence, original clocks/flags and explicit loss
```

An unexpected response, missing loss report or wrong point set fails the command with an assertion. Against a disconnected real endpoint, opening or polling reports failure rather than invented data. Stop collection before changing endpoints.

D values become unsigned 16-bit readings; M values become booleans. This protocol supplies no native time or quality; both remain absent.

4E/ASCII/UDP, remote routes, other device types, block/random reads, writes, remote RUN/STOP and other control commands are not implemented. The observed version label identifies 3E binary framing, not firmware.

Loopback only; the brief specifies no external server image. See the connector README and smoke.toml for the declared limits and host smoke cases.
