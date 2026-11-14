# SNMP counters

Like a meter reader checking numbered counters, this source collects values without controlling the equipment. SNMP v2c only. GET and GETNEXT, bounded subtree Browse, signed integers, unsigned counters, octet strings and OIDs. Exception values, wrong request IDs and error-status fail the poll. Community is an env:NAME credential reference, never a literal setup secret.

From the repository root, with the pinned Rust toolchain and Python 3.11 or later:

```sh
export CARGO_INCREMENTAL=0
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
cargo build --locked -p native-snmp
python3 crates/kyubi-plant-source/tests/probe.py connectors/native-snmp/smoke.toml
```

The probe starts and owns an independent loopback peer, opens the native process, browses and reads the selected points, then injects a corrupt reply or event gap. It prints:

```text
PASS: real protocol reads, Browse, peer evidence, original clocks/flags and explicit loss
```

An unexpected response, missing loss report or wrong point set fails the command with an assertion. Against a disconnected real endpoint, opening or polling reports failure rather than invented data. Stop collection before changing endpoints.

Counters and TimeTicks retain their native numeric type in JSON; TimeTicks is uptime, not an epoch clock. No source timestamp or quality is fabricated.

SNMPv3/authPriv, SET, traps, informs, bulk operations and MIB-name resolution are not implemented.

The second smoke case uses a digest-pinned snmpd image; both native reads and Browse were checked against it. See the connector README and smoke.toml for the declared limits and host smoke cases.

## Change family facts without a Rust edit

The adapter-owned [data file](../../connectors/native-snmp/protocol.toml) is the
reviewed fact table, with its public source. The v2c name, BER version integer and community security shape come from data. USM/v3 remains unsupported.
The shipped data reproduces the existing bytes. After editing reviewed data,
rebuild and qualify the package; no engine edit or new vendor crate is needed.
A genuinely different wire primitive still needs an explicit generic capability.

With the same PowerShell `$python` and checkout as above:

```powershell
& $python tools/build_setup.py -- cargo test --locked -p native-snmp --lib the_community_wire_version
```

Expect the extension test to report `ok`. Invalid/duplicate facts are refused,
with no successful truncated reading or write. The ordinary simulator/probe steps
above remain unchanged. These are protocol/data tests, not equipment qualification.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.

The real fixture can also prove outage and restart without opening a host log:

```powershell
& $python crates/kyubi-plant-source/tests/restart_probe.py connectors/native-snmp/smoke.toml --case native-snmp-server
```

Expect `real native read, fixture-tree kill causes loss, same-owner/address
restart recovers`. The fixture's UDP listener dies with its process tree; restart
retirements check its ownership label. Normal short/deep host smoke additionally
requires main's runner to copy the case's `fixture_credentials` map into each
qualification case (`community`, not `KYUBI_SNMP_COMMUNITY`) and trusted WAL storage.
