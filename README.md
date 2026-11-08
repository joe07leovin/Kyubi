# Kyubi

Kyubi is an **Industrial Evidence and Execution Platform**. It connects plant
and business systems, seals observations into a local append-only write-ahead
log (WAL), and provides replayable evidence and audited execution. The Kyubi
runtime can run on a plant floor, at a site, or on a cloud network that can
reach its sources.

- **Kyubi** owns source adapters, local evidence, and audited execution.
- **Kokonoe** publishes sealed Kyubi data through MQTT JSON and Sparkplug B.
- **Nexo** is the planned central hub for collector registration, site
  visibility, user access, configuration rollout, and command oversight.

The architecture uses protocol-neutral ingress and egress contracts. A PLC,
CRM, CMMS, or ERP adapter handles its own system's protocol. Destination
adapters can rebuild their outputs from the WAL. Adapters at a wire boundary
can use any language that implements the contract.

Today, Kyubi ships a native OPC UA adapter, a documented business ingress
protocol with a Python SDK and read-only openMAINT adapter, and MQTT,
Sparkplug B, and Parquet egress. The current native adapter interfaces are
Rust. An external egress adapter can consume the documented wire outputs
in its own language.

Numeric runtime, recovery, WAL, ingress, publishing, command-host, presentation
and certificate-preparation settings have a local revisioned
[settings database](docs/runtime-settings.md). Open **F1 Configure → Ctrl+G** to
load, edit, review and save with stale-edit protection. Reviewed TOML export/import
uses the same schema and history. Runtime changes require collector restart; the command gateway can explicitly
select that same settings database and requires its own restart.
Existing connection and mapping files remain supported; remaining tuning migrations
are tracked in the [configuration audit](docs/configuration-audit.md).

Existing component limits open with **F1 Configure → Shift+P**. Choose
**Native JSON ingress limits** for approved-source, HTTP header/body and
secret-reference budgets, **Kokonoe MQTT operating settings** for publishing, or
**Native OPC UA command driver** for the separate simulator gateway's operating
limits. The command driver requires an explicit reviewed workspace selection and
gateway restart; changing limits does not grant writes or approve a command. See
[command-driver settings](docs/command-gateway.md#reviewed-native-driver-operating-settings).
All three use reviewed settings files and the same revision action as the form.
Ingress limits activate on collector restart; publishing uses validated worker
replacement. Local business submission still uses an explicit ingress profile.

New native connections use the [shared connection form](docs/adapter-connection-setup.md).
Adapter settings files can preload F1 for testing and reviewed activation; OPC UA
declares discovery scope, timings, retries, queue/history budgets and public client
certificate subject settings there. Existing connection settings open
with Shift+E; a focused signal's read settings open with Ctrl+E. The native source
form declares sampling/queue requests, immutable context, test/review and activation
behavior; file apply binds those changes to its exact review digest. History
availability still depends on the source. Full installed-package
adapter hosting and generic business setup remain in development.

The integration roadmap keeps both configurable JSON endpoints and vendor
plugins on a shared Rust host. A bounded Rust [JSON projection](docs/json-flows.md)
and a read-only [plugin process exchange](docs/plugin-process.md) are implemented.
A bounded [native HTTP GET transport](docs/native-http-read.md) preserves source
bytes through the pure openMAINT plugin in compatibility fixtures.
Generic endpoint hosting and full vendor runtime composition remain in development.
Shared [certificate preparation](docs/shared-certificate-preparation.md) supports
OPC UA identity/leaf trust and reviewed HTTPS CA roots without sharing their
protocol rules. Generic HTTPS connection setup in the TUI remains planned.
The existing Python read runner remains supported during migration of its shared
runtime responsibilities into Rust.
Native [page storage/recovery](docs/native-delivery-recovery.md) preserves the
existing Python outbox format and has an authenticated delivery-to-WAL rehearsal;
scheduled native business instances and generic TUI setup remain unfinished.

## Kyubi data path

Kyubi’s data path separates durable evidence, validation, identity, and
egress.

1. **Ingress and evidence.** Adapters acquire observations. Kyubi durably seals
   them in the local WAL before downstream processing. Gaps and recovery
   references preserve what happened when a source was interrupted.
2. **Fast path.** The design calls for bounded, deterministic checks such as
   source quality, units, rate, range, and spikes. A reading can be provisionally
   accepted against a commissioned identity while windowed validation is
   pending. The full fast-path validation workflow is planned.
3. **Slow path.** The design calls for per-signal windowed checks selected by
   measurement class and sampling characteristics. Goertzel tracks expected
   frequencies, FFT surveys the spectrum, and AR pole estimation with a
   Laplace-domain mapping characterises fitted dynamics where applicable.
   Conservation checks compare related measurements. Verdicts should reference
   the original WAL range. The classifier may propose instrument bindings for
   human commissioning. This workflow is deferred while the model design is
   being decided.
4. **Egress.** Destination adapters project from sealed evidence. Kokonoe serves
   live MQTT JSON and Sparkplug B. Parquet provides portable historical
   extracts. The planned fact ledger will link observations, validation
   verdicts, and commissioned identities so historians, databases, and business
   systems can consume a governed view. Site policy will control what Nexo can
   replicate. Audited commands have a separate approval and readback path.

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
| Business sources | Authenticated durable ingress with a Python connector SDK. Configure can preview one openMAINT page and run a reviewed snapshot traversal through the durable outbox. Recurring scheduling and business write-back remain open. [SDK](connectors/python/README.md) · [openMAINT adapter](connectors/python-openmaint/README.md) |
| Audited commands | The separate opt-in gateway supports a loopback OPC UA simulator write with independent approval, WAL evidence, and confirmation from the normal read path. [Gateway guide](docs/command-gateway.md) |
| Nexo and cloud sync | Fleet registration, site-scoped access, and network replication are planned. WAL import already verifies sealed envelopes and rejects forks. [Cloud WAL design](docs/adr/0004-edge-seals-cloud-stores.md) |

The [regulated WAL matrix](docs/regulated-wal.md) maps existing controls and
remaining evidence to GAMP 5, EU GMP Annex 11, and FDA 21 CFR Part 11. Each
deployment requires validation for its intended use.

## Development

Every developer and agent must read [rules.md](rules.md) before each development
pass and follow its before-editing, implementation and pre-commit gates.

The repository pins the Rust toolchain in [rust-toolchain.toml](rust-toolchain.toml).
The domain and ports live in `crates/kyubi-core`. Protocol, storage, publishing,
and export adapters live in their own crates. `crates/kyubi-bin` wires them
together and `crates/kyubi-tui` owns terminal presentation.

For changes, use formatting, Clippy with warnings denied for the affected
crates, and focused tests with disposable state. The [Linux runner](docs/platform-checks.md)
has named Certificates, Configuration and
Recovery suites, including the history-capable CLI/WAL regression.
The [architecture decisions](docs/adr/) retain the design history. Track delivery and
release evidence separately in the [delivery roadmap](docs/delivery-roadmap.md)
and [verification roadmap](docs/verification-roadmap.md).

## Contributing with AI tools

Every AI-assisted contributor starts with the [AI playbook](AI_PLAYBOOK.md),
[engineering rules](rules.md) and [per-pass checklist](docs/development-checklist.md).
Create or resume a [story](docs/stories/README.md) and separate
[ADR-aligned technical design](docs/designs/README.md) before implementation.
The playbook covers cross-tool handoffs and links current roadmap/qualification
records; it does not assume every client automatically loads repository instructions.
