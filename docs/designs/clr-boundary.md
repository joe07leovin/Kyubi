# Kyubi CLR Boundary Design: Outputs (sink-v2)

Status: Final clean-slate design, ready for approval. Owner's text, 2026-12-01.
Language: Rust.

**Scope:** outbound packages (`kind = "output"`), host-side translation (kyubi-sink-translate), the wire contract (kyubi-output-contract), and the mechanical boundary guards.

**Out of scope:**
- Inbound packages (source-v5), parked for Phase 2. See [clr-inputs.md](clr-inputs.md).
- Contract governance, upgrade carries, signing records and the re-sign UI. These are hole 65 and are parked in their own design.

## 1. Problem statement and architectural goal
Today every output package links kyubi-clr and kyubi-core so it can translate sealed WAL Envelopes inside the package process. Any change to the plant model, ontology, context or sealing format therefore ripples across every output binary, and transport code is coupled to internal domain types.

**Goal:** a strict hourglass boundary.
- The Kyubi host owns the plant model and translation (kyubi-clr).
- Output packages own only transport sessions and vendor wire syntax.
- No output package may reach kyubi-core, directly or transitively, or embed host plant-context or configuration files.

```
                         KYUBI HOST
  [ Sealed WAL + Context + Ontology (kyubi-core) ]
                          │
                          ▼
               [ kyubi-sink-translate ]
                 (kyubi_clr::writer)
                          │
══════ WIRE BOUNDARY (cargo metadata guard: closure(pkg) ∩ M = ∅) ══════
                          │
                          ▼
            [ kyubi-output-contract (C_out) ]   ← zero workspace dependencies
            [ kyubi-output-runtime  (R_out) ]
                          │
      ┌──────────────┬────┴─────┬──────────────┐
      ▼              ▼          ▼              ▼
    Bytes           Row      Metrics        Sealed
  (Kafka, HTTP,  (SQL DBs,  (Sparkplug)  (sealed-link)
   MQTT JSON,     InfluxDB,
   ERP/CMMS)      Parquet)
```

## 2. Division of responsibilities
| Concern | Owner | Notes |
|---|---|---|
| Sealed WAL Envelopes, plant model (kyubi-core), ontology, context | Host | Never crosses the wire boundary. |
| Mapping resolution, unit conversion, LabelInForce text, Sparkplug field filtering | Host (kyubi-sink-translate) | Runs inside `kyubi_clr::writer::Writer`. (owner-approved) The field filter is generic: kyubi-clr applies whatever path filter the host data configures and never names Sparkplug (section 4.4). |
| Committed writer state and byte-identical retries | Host | Retries replay from committed host writer state. |
| Transport sessions, reconnects, backoff, batching | Output package | Protocol-specific lifecycle stays in the package. |
| Vendor wire syntax (SQL types, InfluxDB line protocol, Parquet columns, Sparkplug protobuf) | Output package | No vendor syntax on the output side of kyubi-clr. |
| Database label numbering and per-request existing-field checks | Output package | The CLR sends label text only. Field checks stay per request, so there are no reconnect storms. |
| Sparkplug session state (alias, seq, bdSeq, rebirths) | Output package | The package sends only the metrics handed to it by the host. |

## 3. Wire contract (kyubi-output-contract)
kyubi-output-contract (C_out) is a single leaf crate with zero workspace dependencies. It uses external crates only (serde, serde_json, thiserror) and declares `[package.metadata.kyubi] contract = "output"`.

### 3.1 Four closed wire families (sink-v2)
| Family | Wire form | Host work (kyubi-sink-translate) | Transport work (output package) | Packages |
|---|---|---|---|---|
| Bytes | `Message { bytes, content_type, route, attributes }` | Render the finished payload from the sealed WAL | Deliver over a broker, HTTP or an API | Kafka, MQTT JSON, webhook, notify, template-sink, write-suggest, outbound ERP/CMMS/CRM |
| Row | `TypedRow` (Cell scalars, plain table-shape ModelSchema, LabelInForce text) | Resolve the schema, fields and label text | Map to native SQL types, InfluxDB line protocol or Parquet columns; manage DB label numbering | Postgres, MySQL, SQL Server, InfluxDB, Parquet archive |
| Metrics | `MetricList` (+ optional Snapshot) | Apply the Sparkplug field filter; resolve metrics. (owner-approved) The filter is the generic host-side path filter of section 4.4. | Encode Sparkplug B protobuf; manage session state | MQTT Sparkplug (kyubi-mqtt) |
| Sealed | Opaque wire Envelope bytes + site | Pass the sealed wire bytes | Forward the sealed stream | sealed-link |

- (owner-approved) **Sealed is finished bytes.** The host calls `Envelope::to_wire` (kyubi-core envelope.rs) in kyubi-sink-translate and sends `Sealed { bytes, site, hash }`: the finished wire bytes, the record's sealed site and its hash (sealed-link checks the reply's `Confirmed { sequence, hash }` against it). sealed-link never sees an Envelope and links no kyubi-core.
- (owner-approved) **No exemptions for outputs.** The `carries = "sealed-records"` and `carries = "no-model-data"` manifest keys and every output entry in `crates/kyubi-connectors/tests/model_bytes_reasons.toml` are deleted. sealed-link and template-sink pass the graph guard like every other output; template-sink becomes a Message template on the Bytes family.

- (owner-approved) **Moved in from kyubi-adapter-contract.** `::sink` takes the delivery types of adapter_sink.rs (Request, Operation, Outcome, Reply, Lost, Capability, Declaration, DeliveryPolicy, MappedLine, DescribedField, DescribedSource, ArrivedItem, PreviewItem, PreviewPiece); `::setup` takes connection_setup.rs whole; `::versions` takes adapter_versions.rs except the carry code (section 4.5); the delivery-position types (Bookmark, StartPoint, and a plain `Position(u64)` and `OutputLog(String)` in place of kyubi_core SeqId and LogId) move in too. kyubi-adapter-contract re-exports them, so host callers are unchanged.
- **Table-shape types.** ModelSchema and the column descriptors are fully defined as plain data types in kyubi-output-contract.
- **Wire and format versioning (CLR scope).** kyubi-output-contract includes `::versions` for protocol negotiation (sink-v2) and format version stamps. All output formats start at version 1.
- **Single-contract rule (Phase 2 alignment).** When the parked inbound cutover (source-v5) begins, kyubi-output-contract widens into one shared zero-dependency crate (kyubi-wire-contract), adding `::source` alongside `::sink`, `::setup` and `::versions`. There will never be a separate kyubi-input-contract or a shared parent crate.

## 4. Transport-specific boundaries and exceptions
### 4.1 SQL outputs (Postgres, MySQL, SQL Server)
- Native SQL type names live in each database output's own data file, not in kyubi-clr.
- Label numbering stays with the database; the host sends LabelInForce text only.
- Existing-field checks stay per request, as today, so routine mapping or schema updates do not trigger reconnect storms.

### 4.2 InfluxDB (native-influxdb) and the temporary reader exception
- native-influxdb owns line-protocol encoding (`encode_all`) and the "Will send" field-name previews.
- (owner-approved) **Temporary read-only exception.** The InfluxDB line-protocol reader stays in kyubi-clr, read-only, because two input packages call it directly on origin/main (95991332c): native-telegraf-in (`kyubi_clr::influx_line::parse` and `point_key`, in lib.rs and language.rs) and native-mqtt-in (`kyubi_clr::influx_line::LineProtocol::load`, language.rs:188). Inputs are out of scope until Phase 2 (source-v5), which moves them off kyubi-clr and deletes the reader. Until then:
  - `proof::check` uses a read-only branch.
  - (owner-approved) No input test changes. No native-mqtt-in test calls native-influxdb's `encode_all`: native-mqtt-in does not depend on native-influxdb, and its only `encode_all` is its own Sparkplug encoder (sparkplug_in.rs:774, defined at :798).
  - One workspace-level round-trip test feeds native-influxdb's encoder output into kyubi-clr's reader, so the syntax cannot drift before the reader is deleted in Phase 2.

### 4.3 Parquet (export and archive)
- **Export (kyubi-parquet):** audit columns first. It keeps its own format definition and encode.rs, and does not read native-parquet.
- **Archive (native-parquet):** no audit columns. It keeps its own separate format definition and encoder.

### 4.4 Sparkplug (kyubi-mqtt)
- Field filtering (`context/edge/sparkplug-paths.toml`) moves into the host (kyubi-clr).
- The Sparkplug output package embeds no plant-context files. It transmits only the MetricList and Snapshot frames the host supplies.
- (owner-approved) **Host-owned, generic filter.** The path list stays host data in `context/edge/`, keyed by the output's card data, not by the name Sparkplug. On origin/main the card already says `edge_schema = "sparkplug-paths"` (connectors/native-mqtt-sparkplug/card.toml:17), and the host's edge library loads schemas by that id (kyubi-output-mapping edge.rs; kyubi-collector source_contracts.rs:109).
- (owner-approved) kyubi-sink-translate reads the card's `edge_schema`, loads that schema from the host library and hands its fields with a `from` part to kyubi-clr as a plain path filter. kyubi-clr applies any configured path filter the same way and never names Sparkplug. An output with no edge schema gets no filter.
- (owner-approved) No output package declares, embeds or receives the path list. kyubi-mqtt's `sparkplug_writes` (package.rs:153 `include_str!`) is deleted. sparkplug-paths.toml stays in context/edge/ as host data and keeps its id, since the card already keys it as data. This satisfies rules.md 8 and the no-embedded-host-data scan (section 6).

### 4.5 Host configuration
- `contract_carries` and the host settings (`config/setting-carries.toml`) stay strictly on Kyubi's side. They never move into kyubi-output-contract or any output package.
- (owner-approved) **The carry code stays host-side and untouched.** `Compatibility` (with its `carries` and `upgrades_from`), `Compatibility::carry`, `Carry` and `contract_carries` (which `include_str!`s config/setting-carries.toml) stay in kyubi-adapter-contract's adapter_versions.rs exactly as on main. None of it moves into kyubi-output-contract. kyubi-output-contract::versions takes only `VersionError`, `FORMAT`, `VersionRule`, `Served`, `PeerVersion` and `compare_versions`, which kyubi-adapter-contract re-exports. Hole 65 owns the carry code (appendix); sink-v2 adds no carry (section 7).
- (owner-approved) **Every caller of `carry` on origin/main (95991332c):**
  - (owner-approved) kyubi-collector output_checks.rs:165 and workspace.rs:707 and :732 (`carry_one`): host-side, unchanged.
  - (owner-approved) kyubi-adapter-contract's own tests (adapter_versions.rs `mod tests`, tests/it/saved_connections_carry.rs): host-side, unchanged. They keep covering `carry`.
  - (owner-approved) kyubi-kafka src/tests.rs:705 (`a_saved_payload_shape_carries_into_the_format_setting`, a unit test inside the output crate) and native-webhook tests/it/conformance.rs:62 (`a_saved_webhook_of_either_earlier_form_carries_into_the_format`, an integration test inside the output crate, built with its dev-dependencies): both are inside output crates, so they would trip the graph guard (section 6). They are removed. They test carrying pre-hole-60 saved settings, which the clean slate does not do (section 7).

## 5. Crate topology and shared-helper hygiene
### 5.1 New and core boundary crates
- **kyubi-output-contract (C_out):** `[package.metadata.kyubi] contract = "output"`. Zero workspace dependencies.
- **kyubi-output-runtime (R_out):** `[package.metadata.kyubi] runtime = "output"`. Depends only on C_out and on non-model helpers (kyubi-credentials, kyubi-process).
- **kyubi-sink-translate:** a host crate that implements the translation port over `kyubi_clr::writer::Writer`, wired at the composition root (kyubi-bin).
- (owner-approved) **kyubi-cert:** the certificate part carved out of kyubi-security, with kyubi-fs as its only workspace dependency. What moves: `Error`, `fingerprint`, `Material` (`read`, `read_pinned`, `inspect`, `sha256`), `Encoding`, `CertificateInfo` (`require_current`), and the modules `issue` (key and certificate making) and `pem_file`. What stays in kyubi-security (host-side): the certificate set-up lifecycle that speaks kyubi-adapter-contract's SetupReport (IdentityPaths, ObservedMaterial, Action, Limits, Context, Preparation), `approval` (its TrustRecord is a kyubi-core record kind), `credentials`, `first_run`, `keyring`, `keys`, `release`, `secret_store` and `owners()`. kyubi-security re-exports kyubi-cert, so host callers are unchanged.
- (owner-approved) **kyubi-link-contract:** a leaf with no workspace dependencies holding the sealed-link frames and names that sealed-link takes from kyubi-engine-api today (`link::{Request, Reply}`, `LogName`, `Name`, `link::certificate_site`, the identity `Error`). kyubi-engine-api re-exports them and stays host-side.

### 5.2 Shared helpers cut off from the plant model M
The workspace cargo metadata shows which shared helpers used by outputs transitively reached kyubi-core. Each is fixed:

| Helper crate | Previous model leak | Fix |
|---|---|---|
| kyubi-protocol | Linked kyubi-core directly and via kyubi-security | Drop kyubi-core; replace kyubi-security with kyubi-cert. |
| kyubi-http-sink | Reached kyubi-core for payload and model types | Rewrite against C_out and R_out. |
| kyubi-sparkplug | (owner-approved) Links kyubi-core directly for one type (lib.rs:7 `use kyubi_core::PayloadEncoding`); embeds no file. The embed is in kyubi-mqtt: package.rs:153 `include_str!`s context/edge/sparkplug-paths.toml for the field filter | (owner-approved) kyubi-sparkplug drops kyubi-core and takes Encoding from C_out (MetricList, Encoding). kyubi-mqtt drops the `include_str!`; the filter moves to the host (section 4.4). (owner-approved) The host applies it as a generic path filter keyed by the card's `edge_schema`; no output package holds it. kyubi-sparkplug stays shared with native-mqtt-in, kyubi-sparkplug-write, kyubi-gateway and kyubi-clr. |
| kyubi-sql-sink | Reached kyubi-core for row and schema types | Rewrite against C_out (TypedRow, ModelSchema). |
| (owner-approved) kyubi-adapter-contract | Every output; depends on kyubi-core and kyubi-observation-contract | Setup, versions and delivery-position types go to kyubi-output-contract (section 3); the carry code stays here untouched (section 4.5); the rest (AdapterManifest, MappingRow, the source and write sides, the position and set-aside stores) stays host-side. |
| (owner-approved) kyubi-sink-process | Every output; depends on kyubi-core, kyubi-config, kyubi-wal, kyubi-rules-contract, kyubi-context-contract | Package halves go to kyubi-output-runtime: `server::{serve, Backend}`, `Error`, `data`, `preview`, `sent`, `ledger`. Host halves stay in kyubi-sink-process: ProcessSink, FilePositions, supervise, refusal, adapt, conformance. `package::{manifest, NativeArtifact, enable_*}` leave the package binary: the packaging tool builds the manifest host-side. |
| (owner-approved) kyubi-sink-context | Ten outputs; depends on kyubi-core, kyubi-context-contract, kyubi-sink-process | Removed. `speaks` becomes the package's own versions.toml; `enable` goes to the manifest building; `publication::Layout` goes to kyubi-sink-translate. |
| (owner-approved) kyubi-context-contract | Every output (kyubi-kafka and kyubi-mqtt directly: Snapshot, ConceptLabel, ResolvedContext) | Stays host-side; read by kyubi-sink-translate. Packages get C_out's plain Snapshot and label text. |
| (owner-approved) kyubi-engine-api | sealed-link (link frames, names, `certificate_site`); depends on kyubi-core and kyubi-command-contract | Stays host-side; the frames and names go to kyubi-link-contract (section 5.1). |
| (owner-approved) kyubi-command-contract | sealed-link, through kyubi-engine-api | Stays host-side; gone from sealed-link with kyubi-engine-api. |
| (owner-approved) kyubi-security | Ten outputs (through kyubi-protocol; sealed-link directly; kyubi-sql-sink only under test-support) | Certificate part carved out to kyubi-cert (section 5.1); the rest stays host-side. (owner) sealed-link switches from kyubi-security to kyubi-cert, the same fix as kyubi-protocol. kyubi-sql-sink's test-support keyring fixture moves to the host's conformance tests. |
| (owner-approved) kyubi-config, kyubi-wal | Every output, through kyubi-sink-process's host half | Stay host-side; outputs lose them when they take kyubi-output-runtime in place of kyubi-sink-process. |
| (owner-approved) kyubi-rules-contract | Every output through kyubi-sink-process; native-notify and native-write-suggest directly (RulesRecord, ActionRequest, `rules::LABEL`, `rules::VERSION`) | Stays host-side: the host decodes action requests and sends Bytes messages; the accepted label and version go to each package's versions.toml. |
| (owner-approved) kyubi-observation-contract, kyubi-presentation | Every output (native-parquet directly: `arrow::{Layout, batch}`, QualityWords) | Stay host-side: readings and quality words are resolved into TypedRow by the host; native-parquet builds its Arrow columns from TypedRow with its own format definition (section 4.3). |
| (owner-approved) kyubi-clr, kyubi-context | kyubi-kafka, kyubi-mqtt and native-webhook directly | Host-only, through kyubi-sink-translate. |
| (owner-approved) kyubi-payload, kyubi-history-contract | kyubi-mqtt directly (payload building, gap-recovery outcomes) | Stay host-side; kyubi-mqtt's layout, payload and template building from context move into kyubi-sink-translate, and kyubi-mqtt keeps the MQTT sessions and Sparkplug encoding on C_out and R_out. |
| (owner-approved) kyubi-core | Every output directly | Dropped by every output. |

(owner-approved) The table is complete for `cargo metadata` on origin/main (95991332c), normal and build dependencies, for the twelve outputs kyubi-kafka, kyubi-mqtt, native-influxdb, native-mysql, native-notify, native-parquet, native-postgres, native-sqlserver, native-webhook, native-write-suggest, sealed-link and template-sink: every workspace crate in their closures that reaches kyubi-core has a row.
(owner-approved) Dev-dependencies count too (section 6). On origin/main they add these crates that reach kyubi-core: kyubi-mqtt's native-mqtt-in, kyubi-push-source, kyubi-source-process, kyubi-mapping-csv and kyubi-mapping-xlsx; sealed-link's kyubi-front-door and kyubi-nexo; and kyubi-kafka's dev-dependency on itself (with `test-support`), which is clean once kyubi-kafka is. Every other dev-only crate of the twelve reaches kyubi-core only through a crate with a row above (kyubi-core, kyubi-clr, kyubi-context-contract, kyubi-sink-process and kyubi-sql-sink under `test-support`, kyubi-config). The tests that use them leave the output crates (section 6).
(owner-approved) kyubi-parquet (the export) also reaches kyubi-core through kyubi-presentation. It is host-side, is named by no output card and does not declare `kind = "output"`.

## 6. Mechanical guards (CI-enforced)
- **Dependency-graph guard (cargo metadata).** It is anchored on `log_root = true` (L = kyubi-core) and the plant-model set M: L plus every crate whose closure contains L. The test `outputs_reach_no_model` asserts, for every crate with `[package.metadata.kyubi] kind = "output"`:
  - R_out ∈ closure(pkg);
  - closure(pkg) ∩ M = ∅.
- (owner-approved) **Dev-dependencies count.** closure(pkg) starts from the output crate's normal, build and dev dependencies, then follows normal and build dependencies onward. A test inside an output crate (unit or `tests/`) that needs kyubi-core, sealed Envelopes or host conformance kits trips the guard. Such tests move to the host side (kyubi-sink-process's conformance half or a host integration test crate that runs the package binary by path) or are removed. Package tests use only C_out frames.
- (owner-approved) **Markers (one step of the cutover).** Every output sets `[package.metadata.kyubi] kind = "output"` in its own Cargo.toml; kyubi-core sets `log_root = true`; kyubi-output-contract sets `contract = "output"`; kyubi-output-runtime sets `runtime = "output"`; kyubi-sink-process sets `host = "output"`. The guard names no crate; it finds every anchor by its marker.
- (owner-approved) **Marker completeness (`every_output_declares_kind`).** (owner) Every crate that implements or registers as an output must declare `kind = "output"`, so a new output cannot skip the guard by forgetting the marker. The set is derived from data, not a list.
  - (owner-approved) An output is a `package = true` crate whose Cargo.toml names the crate marked `runtime = "output"` AND that a `connectors/*/card.toml` with `direction = "out"` names in a `[[packages]] crate =` entry. Both must hold.
  - (owner-approved) Helper packages without a card are not outputs. kyubi-http-sink is `package = true` on origin/main (its `[package.metadata.kyubi]`) and will name the runtime, but no card names it, so it is excluded. It sits inside each output's closure, so the graph guard still reaches it.
  - (owner-approved) The test fails if it finds no output, or if a card names a crate that is not in the workspace.
- (owner-approved) **Wired outputs are complete (`every_wired_output_has_card`), a separate assertion.** Every `package = true` crate in kyubi-bin's dependencies (normal or dev, read from `cargo metadata`) whose own dependencies include the crate marked `runtime = "output"` or the crate marked `host = "output"` must declare `kind = "output"` and be named by a `direction = "out"` card. So a real output cannot skip the guard by forgetting its card.
  - (owner-approved) On origin/main the outputs reach kyubi-bin as dev-dependencies (kyubi-kafka, kyubi-mqtt, native-influxdb, native-parquet, native-postgres, native-webhook). kyubi-sql-sink is there too but is not `package = true`. The test fails if it finds no wired output.
- (owner-approved) **Old guards deleted and replaced by the graph guard.** Whichever of these is on main when sink-v2 lands: `kafka_and_webhook_send_only_what_the_clr_writer_builds` (on main, crates/kyubi-connectors/tests/it/architecture.rs); and, from main-work/hole-60-rest, `message_outputs_send_only_what_the_clr_writer_builds`, the output half of `nothing_but_the_clr_writer_builds_bytes_from_the_model`, `crates/kyubi-connectors/tests/clr_pending.toml`, the `carries` manifest key and the output entries of `model_bytes_reasons.toml`. The non-output half (screen answers, input adapters and rules state declaring `model-bytes`) stays.
- **Compile-fail doctests.** kyubi-output-contract and kyubi-output-runtime each include a `compile_fail` doctest that attempts `use kyubi_core::Envelope;`.
- **No embedded host data.** A static scan fails CI if any crate with `kind = "output"`, `contract = "output"` or `runtime = "output"` embeds or references files from `context/` or `config/`. This catches sparkplug-paths.toml, setting-carries.toml and the like.
  - (owner-approved) The scan covers every workspace crate in each output's dependency closure (the same closure as the graph guard, taken from `cargo metadata`), not only the marked crates. So kyubi-mqtt's package.rs:153 embed and kyubi-adapter-contract's setting-carries.toml embed are both caught while those crates sit in an output's closure. Third-party crates.io crates are not scanned.

## 7. Cutover and migration (clean slate)
> "Stop designing around the existing data. Every time we try to stay compatible with the old state, we end up bolting on workarounds and dragging the same mess forward—reworking garbage just creates more garbage." (owner)

- **Clean-slate v1:** all sink-v2 output formats start at version 1.
- **One-time reset on cutover:** back up the existing state, configure outputs fresh on sink-v2, and re-sign each output once.
- **Explicitly excluded:** no automatic upgrade carries, no pre-cutover schema baselines, no old-version readers, no legacy table migrations, no new WAL record numbers, and no new re-sign UI screens.
- **Upgrade behaviour until hole 65 lands:** if a future format version bumps, outputs pause and ask for a manual re-sign, matching today's behaviour.

## 8. Verification plan
- (owner-approved) **Golden byte parity (build-time translation check only):** during the build, on the same machine, feed the same input through the old package path and the new host path across all four wire families (Bytes, Row, Metrics, Sealed) and assert the same bytes. It proves the translation moved without changing; it is not a compatibility promise. Nothing old is kept or read after cutover (section 7), and the check is deleted with the old package path.
- **Planted guard failures:**
  - Adding a kyubi-core dependency to any output package fails `outputs_reach_no_model`.
  - Embedding a `context/` or `config/` file in an output package, C_out or R_out fails the static scan.
- **InfluxDB cross-boundary round trip:** a workspace integration test encodes via native-influxdb and parses via kyubi-clr's read-only line reader.
- **Hostile input and framing:** unit and property tests on C_out and R_out cover oversize frames, invalid Cell depth and malformed payloads.
- (owner-approved) **Hostile input on the Row family:** label text, schema (table and column) names and cell text bound for SQL, InfluxDB or Parquet carry quotes, semicolons, comment markers, newlines, NUL and line-protocol separators (comma, space, equals). Each is always a bound parameter or escaped by the package's own encoder, never spliced into a statement or line; the test reads back exactly the text sent. Text over the configured size limit is refused before the target is called.
- (owner-approved) **Delivery guarantee under test:** nothing is lost, and retries replay the exact committed batch (at-least-once with byte-identical retries, deduplicated where the target supports it). No test asserts zero duplicates.
- (owner-approved) **Load (rules.md 14):** a sustained source rate above what the target accepts, per wire family. The host either keeps up or applies backpressure to the source (bounded queues, the WAL holds the rest), and memory stays bounded. Every sealed record arrives at the target; none is dropped.
- (owner-approved) **Failure mid-batch (rules.md 14):**
  - (owner-approved) The package process crashes mid-batch: the host restarts it and replays the exact committed batch, byte for byte.
  - (owner-approved) The package hangs mid-batch (no reply): the host's deadline fires, it stops the package and replays the same batch; nothing past the committed position is marked sent.
  - (owner-approved) The target fails mid-batch (refuses, disconnects, or confirms only part): the batch is retried byte-identical; rows already written are deduplicated where the target supports it, otherwise they may repeat; nothing is lost.
  - (owner-approved) The target hangs mid-batch: the package's own deadline fires, reports the batch not confirmed, and the host replays it as above.
  - (owner-approved) Each case is logged once: one log line per failure, not one per row or per retry; the test counts the lines.

## Appendix: work parked as separate designs
- **Phase 2, inbound cutover (source-v5):** mirrors sink-v2 in reverse. It:
  - runs kyubi-source-translate (`kyubi_clr::seal`) in the host before WAL batching;
  - uses the Samples, Row, Bytes and Metrics families;
  - widens kyubi-output-contract into kyubi-wire-contract;
  - deletes the temporary InfluxDB reader from kyubi-clr;
  - severs kyubi-names → kyubi-source-process;
  - adds `inputs_reach_no_model`.

  It starts only after sink-v2 merges. See [clr-inputs.md](clr-inputs.md).
- **Hole 65, contract governance and upgrade carries:** owns the human signing records, kinds.toml named-kind allocation, schema-frozen history, shared format carry rules in context/formats, and the re-sign UI and tutorials. It is designed and built independently, on top of the clean-slate v1 CLR boundary. The forward-versioning work from the earlier revisions of this design moves there: declared carry rules, sealed schema and profile versions, carry-forward with no hold, a named re-sign, and collision-proof record numbers.
  - (owner-approved) Hole 65 also owns the carry code that stays host-side in kyubi-adapter-contract (`Compatibility::carry`, `upgrades_from`, `contract_carries`; section 4.5). sink-v2 neither moves nor changes it.
