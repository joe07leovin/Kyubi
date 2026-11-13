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

## Change family facts without a Rust edit

The adapter-owned [data file](../../connectors/native-dnp3/objects.toml) is the
reviewed fact table, with its public source. Group/variation, point kind, flagged scalar width and optional time are data; the example uses a frozen counter.
The shipped data reproduces the existing bytes. After editing reviewed data,
rebuild and qualify the package; no engine edit or new vendor crate is needed.
A genuinely different wire primitive still needs an explicit generic capability.

With the same PowerShell `$python` and checkout as above:

```powershell
& $python tools/build_setup.py -- cargo test --locked -p native-dnp3 --lib another_kind_and_group
```

Expect the extension test to report `ok`. Invalid/duplicate facts are refused,
with no successful truncated reading or write. The ordinary simulator/probe steps
above remain unchanged. These are protocol/data tests, not equipment qualification.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.
