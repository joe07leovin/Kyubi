# DNP3 outstation observations

Like collecting a station’s numbered event slips, this source collects values without controlling the equipment. TCP class-0 integrity followed by class-1/2/3 event reads. Link CRCs, routing, transport fragments and application sequence are checked. Addresses are analog:N, binary:N and counter:N. IIN overflow reports loss; unknown objects fail explicitly. Browse reflects the integrity catalog.

From the repository root, with the pinned Rust toolchain and Python 3.11 or later:

```sh
export CARGO_INCREMENTAL=0
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
cargo build --locked -p native-dnp3
python3 crates/kyubi-plant-source/tests/probe.py connectors/native-dnp3/smoke.toml
```

The probe starts and owns an independent loopback peer, opens the native process, browses and reads the selected points, then injects a corrupt reply or event gap. It prints:

```text
PASS: real protocol reads, Browse, peer evidence, original clocks/flags and explicit loss
```

An unexpected response, missing loss report or wrong point set fails the command with an assertion. Against a disconnected real endpoint, opening or polling reports failure rather than invented data. Stop collection before changing endpoints.

Native 48-bit timestamps, flags and raw value bytes survive. Online/restart/communication-lost/forced flags determine quality; untimed values have no fabricated clock. Application receipt confirmation is deferred to the next Read after the buffered batch drains, never Close. It is not an alarm acknowledgement.

Crash policy: may repeat after a crash, never skips. Event identity includes point index, native time, flags and value bytes; unchanged events replay identically. There is no persisted local cursor; the outstation must retain unconfirmed events. The source contract has no "sealed through" acknowledgement: next-Read confirmation cannot prove durable sealing, so exactly-once and a host-independent never-skip guarantee remain a contract gap. Do not use this as proof of durable event consumption.

Unsolicited operation, application fragmentation, relative-time/CTO objects, packed binary static values, controls, writes and alarm acknowledgement are not implemented. Supported objects: g1v2; g2v1/2; g20v1/2; g22v1/2/5/6; g30v1/2/5/6; g32v1–8.

Loopback only: no independently verified permissive-licence outstation image was selected. No vendor SDK or GPL DNP3 library is included. See the connector README and smoke.toml for the declared limits and host smoke cases.
