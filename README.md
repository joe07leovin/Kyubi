# Kyubi

Kyubi is a local industrial data collector and execution runtime. It connects to
plant and business systems, seals observations into a local append-only
write-ahead log (WAL), and makes those records available for operations,
analysis, and replay. Kyubi can run on a plant floor, at a site, or on a cloud
network that can reach its sources.

- **Kyubi** owns source adapters, local evidence, and audited execution.
- **Kokonoe** publishes sealed Kyubi data through MQTT JSON and Sparkplug B.
- **Nexo** is the planned central hub for collector registration, site
  visibility, user access, configuration rollout, and command oversight.

The runtime and evidence contracts are vendor-neutral. OPC UA is the native
plant adapter today. Business observations use a separate connector contract,
with a Python SDK and a read-only openMAINT adapter. Destination adapters can
rebuild their outputs from the WAL.

## Install and open a workspace

Start with the [release package guide](docs/install.md). The candidate workflow
targets Windows x64, Linux x64, Linux ARM64, and Apple Silicon. The optimized
Windows package passed a local install and upgrade rehearsal. The
[verification roadmap](docs/verification-roadmap.md) records the outstanding
private CI and physical Raspberry Pi checks.

Run `kyubi open` in an interactive terminal. With no selected workspace or
default configuration, Kyubi offers to create a workspace using an existing
empty WAL directory on a supported filesystem. To select an existing workspace,
run `kyubi workspace use <directory>`.

| TUI key | Workspace |
|---|---|
| F1 | Configure connections, collection, and mappings |
| F2 | Operate and inspect source freshness and publication backlog |
| F3 | Inspect WAL evidence |
| F4 | Browse business observations by source and resource |
| F5 | View the applied plant model |
| F6 | View the ontology |

In **Configure**, **Shift+S** shows storage paths and checks the WAL filesystem.
**Shift+A** opens the secured OPC UA preview. Enter an endpoint and an existing
PKI directory, press **Enter** to test, **Ctrl+S** to save an inactive proposal,
then **Ctrl+R** and **y** to review and configure the first connection in a fresh
workspace. Browse that connection, select signals, and review and apply the
collection before running `kyubi run`.

**Shift+B** previews an openMAINT dataset using the workspace's
[business preview settings](connectors/python-openmaint/README.md).

Use `kyubi status` for runtime status and `kyubi verify` to check the WAL. See
the [setup walkthrough](docs/getting-started.md), [Windows setup](docs/windows.md),
[the local demo](docs/workspace-demo.md), and [terminal shortcuts](docs/workspace-shortcuts.md).

## Evidence and integrations

| Capability | Current state |
|---|---|
| Local WAL | Durable acknowledgements, hash-chain verification, explicit gaps, replay, and supported backfill. |
| Kokonoe | MQTT JSON and Sparkplug B publishing with persisted delivery positions. Existing installations configure it under `[weft]`; topic names remain compatible. [Mosquitto guide](docs/weft/README.md) |
| Parquet | `kyubi export-parquet` exports one acknowledged sealed segment, including typed scalar values, gaps, and original record hashes. DuckDB verified the output independently. Mapping enrichment and automatic partitioning remain open. [Export guide](docs/adr/0010-parquet-export.md#first-cli-slice) |
| Business sources | Authenticated durable ingress with a Python connector SDK. openMAINT can preview a page from Configure without delivery, or deliver observations through its outbox. Profile activation and business write-back remain open. [SDK](connectors/python/README.md) · [openMAINT adapter](connectors/python-openmaint/README.md) |
| Audited commands | The separate opt-in gateway supports a loopback OPC UA simulator write with independent approval, WAL evidence, and confirmation from the normal read path. [Gateway guide](docs/command-gateway.md) |
| Nexo and cloud sync | Fleet registration, site-scoped access, and network replication are planned. WAL import already verifies sealed envelopes and rejects forks. [Cloud WAL design](docs/adr/0004-edge-seals-cloud-stores.md) |

The [regulated WAL matrix](docs/regulated-wal.md) maps existing controls and
remaining evidence to GAMP 5, EU GMP Annex 11, and FDA 21 CFR Part 11. Each
deployment requires validation for its intended use.

## Development

The repository pins the Rust toolchain in [rust-toolchain.toml](rust-toolchain.toml).
The domain and ports live in `crates/kyubi-core`. Protocol, storage, publishing,
and export adapters live in their own crates. `crates/kyubi-bin` wires them
together and `crates/kyubi-tui` owns terminal presentation.

For changes, use formatting, Clippy with warnings denied for the affected
crates, and focused tests with disposable state. The
[architecture decisions](docs/adr/) retain the design history. Track delivery and
release evidence separately in the [delivery roadmap](docs/delivery-roadmap.md)
and [verification roadmap](docs/verification-roadmap.md).
