# The CLR behind inputs (inbound cutover)

Status: **Parked** (owner, 2026-12-01). Work on it starts only after sink-v2 (the CLR in front of outputs, [clr-boundary.md](clr-boundary.md)) has merged. When it is picked up, it goes through the usual critique and approval before any build.
Language: Rust.

## The problem
Today every source package and business-ingest package links kyubi-clr and kyubi-core so that it can call `kyubi_clr::seal` inside the package process. That covers about 17 OT source crates, plus kyubi-plant-source, kyubi-push-source and kyubi-http-common. As a result:
- Any change to the model, ontology or sealing ripples across about 20 input binaries.
- External polyglot connectors (java-plc4x, the Python SDK/outbox) must speak Kyubi's internal sealing shapes.
- kyubi-clr still holds the InfluxDB line-protocol reader used by native-telegraf-in and native-mqtt-in, because the reader depends on a core type. That leaves a vendor wire syntax inside the CLR. This is the input-side hole recorded in clr-boundary.md.

## Decision 1: the CLR runs in the host, before WAL sealing
This mirrors sink-v2 in reverse: the package reads the external protocol, and the host translates and seals.
- **New host stage.** kyubi-source-process gains a port, TranslateIn, with `open(setup, mappings)` and `seal(batch) -> Vec<Envelope>`. A new crate, kyubi-source-translate, implements it over `kyubi_clr::seal` and the business profiles. It is wired at the composition root (kyubi-bin).
- **Host boundary.** Translation runs in the host just before kyubi-collector's Batcher seals batches into the WAL. Source and business packages never build an Envelope and never touch kyubi-core, kyubi-context or kyubi-business.
- **State stays where it belongs.** Protocol sessions, polling loops, PLC subscriptions, reconnect backoff, and HTTP/webhook listeners stay in the package. Mapping resolution, unit/ontology lookup and sealing stay in the host.

## Decision 2: wire families (source-v5)
Packages emit one of four model-free inbound families. They are the exact mirror of sink-v2.

| Family | Wire form on source-v5 | Package (transport) work | Host (kyubi-source-translate) work | Packages |
|---|---|---|---|---|
| Samples | `Sample { channel, value, ts_ms, quality }` | Poll or subscribe to the protocol; map wire types to contract scalars | Resolve mapping and ontology; seal the Envelope | Modbus, OPC UA, S7, BACnet, FINS, IEC 104, DNP3, CIP, MELSEC, MTConnect, OPC DA, Java PLC4X |
| Row | `TypedRow` (Cell scalars plus column names) | Run the SQL query, or parse line protocol into contract Cells | Map columns via the reader profile; seal the Envelope | native-sql-in, native-telegraf-in, native-mqtt-in (line protocol) |
| Bytes | `Message { bytes, content_type, route, attributes }` | Receive the raw HTTP, webhook, broker or API payload | Run the endpoint or business profile, map onto the plant model, seal | native-http-in, http-json, graphql, grpc, websocket, ERP/CMMS/CRM business profiles |
| Metrics | `MetricList` (plus birth/template metadata) | Decode Sparkplug B protobuf using the contract Encoding | Map Encoding to PayloadEncoding, resolve points, seal | kyubi-mqtt (inbound Sparkplug) |

- **Closes the InfluxDB hole.** native-telegraf-in and native-mqtt-in parse line protocol into Row cells on the transport side, so the InfluxDB reader can be deleted from kyubi-clr. kyubi-clr then has no vendor syntax in either direction.
- **Unifies OT and business systems.** ERP, CMMS and CRM adapters emit Bytes or Row frames on the same contract. business-v1 folds into source-v5, or shares the same runtime.

## Decision 3: crates and the guard
- **Contract (owner, 2026-12-01: decided).** There is no separate input contract and no extra common crate. The single zero-dependency contract built for outputs (kyubi-output-contract, see clr-boundary.md) is widened, when this cutover starts, into the one shared wire contract. It gains a `::source` module beside `::sink`, `::setup` and `::versions`. Cell, MetricList, Encoding and Message exist once, so kyubi-sparkplug stays bidirectional with no conversion glue, and the guard keeps its single-leaf contract anchor. The sink-v2 build is not changed for this.
- **Runtime (R_in).** kyubi-input-runtime, with `runtime = "input"`. It depends on C_in, kyubi-credentials and kyubi-process, and sits outside M. It absorbs the package halves of kyubi-source-process, kyubi-plant-source, kyubi-push-source and kyubi-http-common.
- **Guard extension.** It reuses the exact bottom-up rule from clr-boundary.md: L is `log_root = true` (kyubi-core), and M is the plant model.
  - Every input package declares `[package.metadata.kyubi] kind = "input"`.
  - The test `inputs_reach_no_model` asserts, for every crate with `kind = "input"`: `R_in ∈ closure(input)` and `closure(input) ∩ M = ∅`.
  - The same compile-fail proof (`use kyubi_core::Envelope;`) applies to C_in and R_in.
  - The split also severs the back-edge from kyubi-names to kyubi-source-process.

## Sequencing and verification
- **Fixtures.** Capture deterministic golden WAL Envelopes from the source and business packages before the cutover, including Telegraf/MQTT line protocol and Java PLC4X.
- **Foundations.** Widen the shared contract with `::source`, then build R_in and kyubi-source-translate, with unit tests, proptests and hostile-input framing tests (oversize frames, invalid Cell depth, bad base64).
- **Cutover.** Port the OT sources, business profiles and java-plc4x to source-v5. Delete source-v3/source-v4 and the kyubi-clr InfluxDB reader. Enable `inputs_reach_no_model` with planted graph-failure tests. Verify golden WAL parity byte for byte.
