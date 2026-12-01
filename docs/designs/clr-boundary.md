# Kyubi CLR Boundary Design: Outputs (sink-v2)

Status: APPROVED by owner 2026-12-01 (design review closed); frozen for build.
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
- (owner-approved) In scan terms: no output, and no workspace crate in its dependency closure, embeds (`include_str!`/`include_bytes!`) a file from outside its own folder (section 6).
- (owner) A package's own folder is its crate folder plus its own `connectors/<name>/` card folder: the folder whose card names the package, derived from data, not a list. `context/`, `config/` and other connectors' folders stay forbidden. A shared helper without a card is restricted to its own crate folder only.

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

- (owner-approved) **Moved in from kyubi-adapter-contract.** `::sink` takes the delivery types of adapter_sink.rs (Request, Operation, Outcome, Reply, Capability, Declaration, DeliveryPolicy, MappedLine, DescribedField, DescribedSource, ArrivedItem, PreviewItem, PreviewPiece), with Operation and Outcome rewritten for sink-v2 (section 3.2); (owner-approved) `::setup` takes only the plain data types of connection_setup.rs, listed in section 3.3, with `SetupError::Failed`'s source made plain (section 3.2); the setup logic stays host-side; `::versions` takes adapter_versions.rs except the carry code (section 4.5); the delivery-position types (Bookmark, StartPoint, and a plain `Position(u64)` and `OutputLog(String)` in place of kyubi_core SeqId and LogId) move in too. kyubi-adapter-contract re-exports them. (owner-approved) The host callers change with the wire messages; section 3.2 lists them.
- (owner-approved) **Not moved, not on the wire.** `OldLayout`, `Opened` and the envelope helpers beside them (`is_opened`, `host_wire`, `in_force_wire`, `decode_in_force`, `opened_of`, `with_opened`, `to_delivery`, `decode_delivery`, `decode_chain`, `decode_batch`; adapter_sink.rs:477-677), `MappingRow` and `KeptInForce` stay host-side in kyubi-adapter-contract: each names kyubi_core Envelope, SeqId or ChannelId. `Lost` is new in C_out (section 3.2); origin/main's adapter_sink.rs has no `Lost`.
- **Table-shape types.** ModelSchema and the column descriptors are fully defined as plain data types in kyubi-output-contract. (owner-approved) Section 3.4 defines them in full.
- **Wire and format versioning (CLR scope).** kyubi-output-contract includes `::versions` for protocol negotiation (sink-v2) and format version stamps. All output formats start at version 1.
- **Single-contract rule (Phase 2 alignment).** When the parked inbound cutover (source-v5) begins, kyubi-output-contract widens into one shared zero-dependency crate (kyubi-wire-contract), adding `::source` alongside `::sink`, `::setup` and `::versions`. There will never be a separate kyubi-input-contract or a shared parent crate.

### 3.2 Protocol sink-v2 (`CONTRACT = "sink-v2"`, `VERSION = 2`)
(owner-approved) Every type below is plain data in kyubi-output-contract::sink (String, u64, bytes, Vec, Option and each other); none names a kyubi-core type. `Position` and `OutputLog` are the section 3 types. Request and Reply keep their shape (`version`, `request_id`, `operation` / `outcome`).

(owner-approved) **Deliver.**
```
Deliver   { through: Position, packets: Vec<Packet>, window: Option<NonZeroUsize> }   // (owner-approved)
Packet    { at: Position, form: Form }                                                // (owner-approved)
Form      = Message(Message) | TypedRow(TypedRow) | MetricList(MetricList) | Sealed(Sealed)  // (owner-approved)
Message   { bytes, content_type, route, attributes }                                  // (owner-approved) Bytes family
TypedRow  { table, shape, cells: Vec<RowCell>, audit, schema: Option<ModelSchema> }   // (owner-approved) Row family
MetricList{ metrics: Vec<Metric>, audit, snapshot: Option<Snapshot> }                 // (owner-approved) Metrics family
Snapshot  { id: String, basis: Position, metrics: Vec<Metric> }                       // (owner-approved)
Sealed    { bytes, site, hash }                                                       // (owner-approved) Sealed family
```
- (owner-approved) `through` is the last record of the run; `at` only increases within `packets`, and every `at` is at most `through`. A record the host confirms itself (not sent) or sets aside (refused by the CLR) has no packet.
- (owner-approved) `window` is today's in-flight window (adapter_sink.rs:195-196), sent only to a package declaring `Capability::Window`.
- (owner-approved) Deliver no longer carries `envelopes`, `old_layouts`, `opened`, `contract`, `lines` or `in_force` (adapter_sink.rs:190-222). The host has already applied the lines, the contract and the record in force when it translated, so the packets are finished. Where a target stores the contract name, the host puts it in a cell or attribute.
- (owner-approved) **TypedRow carries its ModelSchema.** `schema` is present on the first TypedRow of each table in every Deliver, absent on the rest of that table in the same Deliver. So every Deliver is self-contained: a retry is byte-identical, and a package restarted mid-run gets the schema with the next batch, with no reconnect. A schema change (a re-signed contract, a new mapped field) reaches the package with the next batch the same way. RowCell keeps today's name, column type, role and cell (kyubi-clr output.rs:2274) plus `field: Option<String>`, the mapped field label for "Will send". The CLR's own losses (`TypedRow.losses`, `MetricList.losses`, output.rs:2299, :2395) stay host-side.
- (owner-approved) **The Metrics form carries the optional Snapshot**, matching the four-family table (3.1). Only `MetricList` has a `snapshot` field; no other form can carry one. `snapshot` is present only for an output whose format declares one. The package applies it before that packet's metrics. `id` is a hash of the template and point state and `basis` is the log position it reflects; the same id on a retry is a no-op, so a retry emits no extra NBIRTH or bdSeq change. A package that cannot apply a Snapshot answers `Failed`, never `Refused`.

(owner-approved) **Delivered and Refused.**
```
Delivered { through: Position, window: Option<NonZeroUsize>, lost: Vec<Lost> }  // (owner-approved)
Lost      { at: Position, reason: String }                                      // (owner-approved)
Refused   { at: Position, reason: String }                                      // (owner-approved)
```
- (owner-approved) `Delivered.through` echoes the request's `through` once every packet is confirmed by the target. `window` is the window actually used, as today.
- (owner-approved) `lost` names packets the package confirmed but the target knowingly did not keep (wire-level losses only). Each `at` must be a packet's `at` in the batch; the host logs each once and counts them. The host counts the CLR's own losses from what it translated.
- (owner-approved) `Refused { at }` names the `at` of a packet in the batch the target will never accept: every packet before it was confirmed, nothing after it was sent. `reason` is today's one credential-redacted line (adapter_sink.rs:293), unchanged. The host translates the prefix before `at` again, commits it, sets `at` aside and moves on.
- (owner-approved) The host answers Protocol for a `through` that does not echo the request, or an `at` (Refused or Lost) that is not a packet of the batch.

(owner-approved) **Render replaces Preview.**
```
Render   { packets: Vec<Packet>, limit: NonZeroUsize }        // (owner-approved)
Rendered { items: Vec<PreviewItem>, more: u64 }              // (owner-approved)
```
- (owner-approved) Render takes the same packets Deliver would take for a few recent records (a MetricList with its Snapshot renders the birth too) and sends nothing. Rendered keeps today's Previewed body (adapter_sink.rs:311-317): one PreviewItem per request, row, line or message, each a `place` (secrets masked) and `pieces: Vec<PreviewPiece>`, at most `limit` items, `more` the items beyond the limit. Each PreviewPiece names the RowCell's `field` that produced it. Render carries no lines, `old_layouts` or `opened` (adapter_sink.rs:244-259).
- (owner-approved) `Capability::Preview` is renamed `Render`. `Capability::Mapped` is removed: every package now writes from host-applied lines.

(owner-approved) **Open.**
```
Open { log: OutputLog, settings: SetupDraft, fields: Vec<DescribedField> }  // (owner-approved)
```
- (owner-approved) Open no longer carries `mappings: Vec<MappingRow>` (adapter_sink.rs:187). MappingRow stays host-side. `fields` are the plain mapped field names (DescribedField: name, native, source) the package needs for setup and validation at open, for example the columns a SQL output creates or checks before the first write.
- (owner-approved) Open's `fields` are only the initial set. Section 4.1 still holds: existing-field checks stay per request. Each TypedRow names its cells and, per Deliver, carries its ModelSchema, so the package checks the fields of each request against what the target holds, and a schema change arrives with the next TypedRow and ModelSchema, with no reopen and no reconnect.
- (owner-approved) **Describe still gets its current lines per request**, unchanged: `Describe { only, lines: Vec<MappedLine> }` (adapter_sink.rs:225-234). The host sends the current signed lines with each Describe, as kyubi-sink-process lib.rs:969 does today, so a re-signed contract reaches Describe without a reopen. Arrived, PeerVersions, Validate, Maintain and Close do not change.

(owner-approved) **Host-only inputs stay off the wire.** `old_layouts`, `opened` and `in_force` (adapter_sink.rs:189-259) and the `OldLayout` and `Opened` types are deleted from the protocol. The host still uses them, before translating: kyubi-sink-translate reads old-layout envelopes by their record length, takes the at-rest-opened inner record in place of the sealed one, and seeds the writer with the record in force on resume (lib.rs:224, :1502). None of them is in the C_out move list (section 3).

(owner-approved) **Setup error made plain.** connection_setup.rs:31 `source: kyubi_core::AdapterError` (a `Box<dyn Error + Send + Sync>`, kyubi-core error.rs:206) becomes `source: ErrorText`, a plain contract error in kyubi-output-contract::setup:
```
ErrorText { kind: String, message: String }   // (owner-approved) implements Display and std::error::Error
```
- (owner-approved) The host converts with From: kyubi-output-contract implements `From<Box<dyn std::error::Error + Send + Sync>> for ErrorText` over std types only (kind `"failed"`, message the source's text), so the host's `kyubi_core::AdapterError` converts with `.into()` and no kyubi-core name reaches C_out. The way back is std's own `From<E: Error> for Box<dyn Error + Send + Sync>`. `ErrorText::new(kind, message)` sets another kind. A host-side From impl from kyubi-core's alias is not possible (orphan rule: both types are foreign there).
- (owner-approved) `SetupError::Failed { message, source }` keeps its fields and `#[source]`, so `error.source()` still gives the underlying text (kyubi-adapter-contract tests/it/typed_errors.rs:105). The 25 `SetupError::Failed` sites on origin/main (kyubi-collector, kyubi-config, kyubi-ingest-json, kyubi-opcua-common, kyubi-mqtt settings.rs, connection_setup.rs:745 and its tests/it/typed_errors.rs) change `Box::new(source)` to `source.into()` or `ErrorText::new(..)`.

(owner-approved) **Host-side callers that change.** "Host callers are unchanged" no longer holds:
- (owner-approved) kyubi-sink-process src/lib.rs: preview (:571-598, Preview to Render over translated packets), `open_session` (:744, Open with `fields`), `deliver_run` (:839-871, Deliver from translated packets; Delivered with `lost`), the in-force handling (:224, :1502, :1772, :1985, now fed to the translator), and its test frames (:1516, :1554).
- (owner-approved) kyubi-sink-process src/server.rs (`serve`, `Backend`; moves to kyubi-output-runtime, section 5.2): Backend takes `open(log, settings, fields, credentials)`, `deliver(packets)`, `render(packets, limit)`; it no longer decodes envelopes or takes `contract`, `lines` or `resume`. tests/it/server.rs follows.
- (owner-approved) Tests built on the envelope frames move host-side or are rewritten on packets: kyubi-adapter-contract tests/it/opened_delivery.rs, kyubi-bin tests/it/output_agrees.rs (:376-459) and old_site_delivery.rs, kyubi-collector src/at_rest_tests.rs (:490-551), native-webhook tests/it/typed_readings.rs (:125-130), kyubi-kafka src/tests.rs (:52).

### 3.3 Setup: only the plain data types move (owner-approved)
(owner-approved) From kyubi-adapter-contract src/connection_setup.rs on origin/main, exactly these move to kyubi-output-contract::setup, with their fields, serde attributes and derives unchanged: `SetupError` (source as `ErrorText`, section 3.2; with its `From<String>`, `From<&'static str>` and its redacting `Debug`, :713-733), `DECLARATION_VERSION`, `SetupDeclaration`, `SetupValueKind`, `ListElement`, `SetupOption`, `SetupField`, `SettingsApply`, `SetupAdapter`, `SetupAction`, `SetupIntent`, `SetupDraft` (with its redacting `Debug` and its private serde helper `unique_settings_values`, :686, which refuses a repeated key while decoding), `SetupReport` and `SetupReview`.
(owner-approved) From src/device_identity.rs only the two plain types that `SetupAdapter.device_identity` (connection_setup.rs:232) names move with it: `Part` and `Kind` (device_identity.rs:61, :73).
(owner-approved) Everything else stays host-side in kyubi-adapter-contract, as a local extension trait over the C_out types (an inherent impl on a foreign type is not possible):
- (owner-approved) The methods: `SetupDeclaration::validate`; `SetupAdapter::{validate, validate_draft, validate_draft_details, initial_draft, apply_change, with_essentials}`; `SetupField::{is_essential, validate_declaration, validate_value, constraints, cycle, display_value}`. `validate_value` calls `kyubi_credentials::reference_parts` (connection_setup.rs:499), which stays host-side with it.
- (owner-approved) device_identity: `validate`, `address`, `network_host` and `DeviceIdentityError`, which reach fault_control (`canonical_device_address`, `FaultControlError`; device_identity.rs:11, :114, :167, :182).
- (owner-approved) fault_control.rs whole.
- (owner-approved) `SettingsEditor`, `SettingsActivation` and `ConfigurationSettingsOwner` (connection_setup.rs:577-683): settings owners transform the host's saved configuration.
- (owner-approved) configuration.rs, installed_sources.rs and adapter.rs: nothing in them moves, and no moved type names them.
(owner-approved) So kyubi-output-contract keeps zero workspace dependencies: no kyubi-credentials, no kyubi-core.
(owner-approved) Output code that calls the setup logic today changes: kyubi-kafka src/lib.rs:697, kyubi-mqtt src/package.rs:928 and src/settings.rs:123, :154, and kyubi-sql-sink src/lib.rs:545 call `validate_draft_details`. The host validates the draft before Open, as kyubi-sink-process src/lib.rs:406 already does, and the package receives a validated `SetupDraft`. kyubi-mqtt's `MqttSettingsOwner` (settings.rs:285, a `ConfigurationSettingsOwner`; no crate outside kyubi-mqtt uses it, lib.rs:10 only re-exports it) leaves the package. Output tests that call `initial_draft` (kyubi-kafka src/tests.rs:689; native-influxdb src/describe_tests.rs:64, :262, tests/conformance.rs:27; kyubi-sql-sink src/names_walk.rs:238, src/profile.rs:1352) build their draft from the declared fields or move to the host conformance tests.

### 3.4 Row and Metrics types in full (owner-approved)
(owner-approved) All are plain data in kyubi-output-contract::sink with public fields, `Debug`, `Clone`, `PartialEq`, `Serialize` and `Deserialize`. kyubi-clr keeps its own output.rs types; kyubi-sink-translate converts them, dropping the CLR's losses (section 3.2).
```
Shape      = Reading | Context | Gap                                        // (owner-approved) as kyubi-clr output.rs:430
ColumnType = Bool | I8 | I16 | I32 | I64 | U8 | U16 | U32 | U64 | F32 | F64 | Text | Bytes | TimeMs   // (owner-approved) output.rs:810
Role       = Tag | Field | Time | Metric | Property                         // (owner-approved) output.rs:832
Cell       = Null(ColumnType) | Bool(bool) | I8(i8) | I16(i16) | I32(i32) | I64(i64) | U8(u8) | U16(u16) | U32(u32) | U64(u64) | F32(f32) | F64(f64) | Text(String) | Bytes(Vec<u8>) | TimeMs(i64)   // (owner-approved) output.rs:2155
RowCell    { name: String, column_type: ColumnType, role: Role, cell: Cell, field: Option<String> }   // (owner-approved)
Audit      { log_name: String, log: String, position: u64, hash: String, format: String, contract: String }   // (owner-approved) output.rs:1813
ModelSchema{ table: String, shape: Shape, columns: Vec<ColumnSpec> }        // (owner-approved)
ColumnSpec { name: String, column_type: ColumnType, role: Role, max_bytes: Option<u64>, field: Option<String> }   // (owner-approved)
Metric     { name: String, datatype: Option<String>, value: Cell, timestamp_ms: Option<i64>, alias: Option<u64>, is_null: bool, properties: Vec<Property> }   // (owner-approved) output.rs:2352
Property   { name: String, datatype: String, value: Cell }                  // (owner-approved) output.rs:2332
Encoding   = F32Be=1 | I16Be=2 | U16Be=3 | Json=4 | Bytes=5 | F64Be=6 | I32Be=7 | U32Be=8 | I64Be=9 | U64Be=10 | I8=11 | U8=12 | Bool=13 | Utf8=14   // (owner-approved) #[repr(u8)], as kyubi-core channel.rs:16
```
- (owner-approved) **Audit** keeps `headers()`, the six (name, value) pairs in today's fixed order (`kyubi-log`, `kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`, `kyubi-format`, `kyubi-contract`; output.rs:1847), so every transport names them alike. It is std-only.
- (owner-approved) **ModelSchema** is the table drawn once: `columns` in the order the cells come, one per RowCell name; `max_bytes` is the profile's limit for a Text or Bytes column (kyubi-clr FieldRule, output.rs:865), `field` the mapped field label. Native type names are not in it (section 4.1). A RowCell whose name is not a column of its table's ModelSchema is answered Protocol by the package.
- (owner-approved) **Metric** keeps the codec's datatype name as a string, as today; the session sets `alias` from its birth (MetricList's `aliased`, output.rs:2415, becomes the package's own step).
- (owner-approved) **Encoding replaces `kyubi_core::PayloadEncoding` in kyubi-sparkplug** (lib.rs:7; used only by `DataType::of`, lib.rs:249). `DataType::of` takes C_out's Encoding, so kyubi-sparkplug drops kyubi-core. Its callers (kyubi-mqtt kokonoe_sparkplug.rs:634, :691, :758, kokonoe_template.rs:359) pass Encoding. The host converts between the two with one exhaustive function in kyubi-sink-translate (`fn encoding(kyubi_core::PayloadEncoding) -> Encoding` and back), so a new variant on either side fails to compile; a `From` impl is not possible there (orphan rule, both types foreign). `ScalarValue` and `decode_scalar` stay in kyubi-core.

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
- (owner-approved) **The encoder moves in.** On origin/main (95991332c) line protocol is written by kyubi-sql-sink's `Layout::influx_lines` (crates/kyubi-sql-sink/src/layout.rs:584), and native-influxdb has no encoder of its own. That encoder moves from kyubi-sql-sink into native-influxdb, takes C_out's TypedRow, and is the `encode_all` named above.
- (owner-approved) The rest of kyubi-sql-sink's InfluxDB syntax moves with it: the `Influx` settings and the columns' `influx_name` (layout.rs:86, :97), `validate_influx` (:557), `influx_roles` (:311), `context_layout::influx` (context_layout.rs:558), and `mapped::{INFLUX_TIME, influx_emitted, InfluxKey, influx_keys}` (mapped.rs:56-107). kyubi-sink-process's `preview::influx` (preview.rs:85, the line splitter for "Will send") moves to native-influxdb too, so it does not land in kyubi-output-runtime with `preview`.
- (owner-approved) Afterwards kyubi-sql-sink owns no InfluxDB syntax.
- (owner-approved) The round-trip test names the moved function: it encodes with native-influxdb's encoder (formerly kyubi-sql-sink `Layout::influx_lines`) and parses with kyubi-clr's read-only reader. kyubi-bin tests/it/output_agrees.rs:525, which calls `layout.influx_lines` today, calls native-influxdb's encoder instead.

### 4.3 Parquet (export and archive)
- **Export (kyubi-parquet):** audit columns first. It keeps its own format definition and encode.rs, and does not read native-parquet.
- **Archive (native-parquet):** no audit columns. It keeps its own separate format definition and encoder.
- (owner-approved) **The readings shape moves host-side.** native-parquet's `mapped_layout` embeds context/edge/parquet-readings.toml (crates/native-parquet/src/lib.rs:144). That is plant-model shape data, so it moves host-side exactly like the Sparkplug path filter (section 4.4): the card already says `edge_schema = "parquet-readings"` (connectors/native-parquet/card.toml:9); kyubi-sink-translate loads that schema from the host edge library, applies it, and sends Row packets with ModelSchema. native-parquet no longer reads it. parquet-readings.toml stays in context/edge/ as host data and keeps its id.
- (owner-approved) **The archive receives finished Rows.** native-parquet gets Deliver packets of TypedRow with their ModelSchema (sections 3.2, 3.4), like the SQL outputs. It never sees a sealed envelope, holds no `kyubi_clr::writer::Writer` and calls no kyubi_clr; it answers Delivered, Lost or Refused like every output.
- (owner-approved) **Dropped under the clean slate (section 7):** the `_raw` table (the copy of each sealed record), the per-position `_ledger` table and the predecessor archive (a v2 manifest continuing a v1 archive, with its read-only `v1.rs`). A new archive starts at the first position it is delivered; existing archives are not continued or read. This replaces docs/designs/parquet-archive-clr.md's delivery, `_raw` and `_ledger` parts.
- (owner-approved) Gap, not fixed here: parquet-archive-clr.md kept `_raw` so that telemetry.md:461 ("nothing retires before it is archived") meant a full copy. Without it the archive holds only the rows the profile writes; records not sent or set aside are in no archive file. Whether retention may retire them is hole 80's decision, not sink-v2's.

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
| kyubi-sql-sink | Reached kyubi-core for row and schema types | Rewrite against C_out (TypedRow, ModelSchema). (owner-approved) Its InfluxDB syntax moves to native-influxdb (section 4.2); afterwards it owns none. |
| (owner-approved) kyubi-adapter-contract | Every output; depends on kyubi-core and kyubi-observation-contract | (owner-approved) The plain setup types (section 3.3), versions and delivery-position types go to kyubi-output-contract (section 3); the setup logic, device_identity and fault_control stay here; the carry code stays here untouched (section 4.5); the rest (AdapterManifest, MappingRow, the source and write sides, the position and set-aside stores) stays host-side. |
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
- **No embedded host data.** (owner-approved) A static scan fails CI if any crate with `kind = "output"`, `contract = "output"` or `runtime = "output"`, or any workspace crate in an output's dependency closure, embeds (`include_str!`/`include_bytes!`) a file from outside its own folder. This rule replaces the earlier "files from `context/` or `config/`". This catches sparkplug-paths.toml, setting-carries.toml and the like.
  - (owner) **Own folder, derived exactly.** For a workspace crate P (name from `cargo metadata`), own(P) is the union of:
    - P's crate folder (the directory of P's Cargo.toml);
    - every `connectors/<name>/` folder whose `card.toml` has a `[[packages]]` entry with `crate = "P"`. The folder is the one holding that card.toml; the scan reads every `connectors/*/card.toml` to build this map, so no folder or crate is listed in code.
  - (owner) A crate that no card names (a shared helper such as kyubi-sql-sink, or a cardless package such as template-sink) has own(P) = its crate folder only.
  - (owner) An embed's target is resolved to a real path (relative to the source file, `CARGO_MANIFEST_DIR` expanded, `..` and symlinks resolved) and is a hit unless it lies inside own(P). An absolute path is always a hit. `context/`, `config/`, another crate's folder and another card's folder are never in own(P), so they stay forbidden.
  - (owner) A card folder belongs only to the package its card names. If two cards name P (native-mysql: native-mysql and native-mariadb; native-postgres: native-postgres and native-timescaledb; kyubi-mqtt: native-mqtt and native-mqtt-sparkplug), both folders are P's, and no other crate may embed from them.
  - (owner) The scan only decides where a file may sit. A file in a package's own card folder that feeds `kyubi_clr::writer` is still host-side work; the graph guard catches the code that reads it (section 6.1, translation part).
  - (owner-approved) The scan covers every workspace crate in each output's dependency closure (the same closure as the graph guard, taken from `cargo metadata`), not only the marked crates. So kyubi-mqtt's package.rs:153 embed and kyubi-adapter-contract's setting-carries.toml embed are both caught while those crates sit in an output's closure. Third-party crates.io crates are not scanned.
  - (owner-approved) `OUT_DIR` embeds (build-script output) are inside the build and are not hits. Test code counts: unit tests and `tests/` are in the closure through dev-dependencies (section 6, dev-dependencies count).
- (owner-approved) **kyubi-process moves its own file in.** kyubi-process/src/storage.rs:17 embeds config/process-storage.toml. That file moves into crates/kyubi-process/ (crates/kyubi-process/process-storage.toml) and storage.rs embeds it from there.
  - (owner-approved) Readers of config/process-storage.toml by path on origin/main (95991332c), from `git grep`: only .github/affected.toml:202 (the `[[inputs]]` entry mapping it to kyubi-process). It is updated to the new path. No tool, test, doc or installer file names it.

### 6.1 Embedded-file sweep on origin/main (95991332c)
(owner-approved) Method: the closure is every output named by a `direction = "out"` card (14 cards: native-influxdb, native-kafka, native-mariadb, native-mqtt, native-mqtt-sparkplug, native-mysql, native-notify, native-parquet, native-postgres, native-sqlserver, native-timescaledb, native-webhook, native-write-suggest, sealed-link; 11 crates) plus template-sink, with their normal, build and dev path dependencies, then normal and build path dependencies onward (`cargo metadata --no-deps` plus each Cargo.toml), plus kyubi-process, kyubi-sql-sink, kyubi-http-sink, kyubi-sparkplug, kyubi-protocol, kyubi-security, kyubi-adapter-contract, kyubi-sink-process, kyubi-credentials and kyubi-fs. kyubi-output-runtime, kyubi-output-contract, kyubi-cert and kyubi-link-contract are planned and must start with no hit. 51 crates; every `.rs` file in each crate folder was scanned.

(owner-approved) Result: 253 hits in 33 crates. No hit in kyubi-sparkplug, kyubi-protocol, kyubi-http-sink, kyubi-credentials, kyubi-fs, kyubi-retry, kyubi-strict, kyubi-syntax, kyubi-package or kyubi-http-authorization, nor in the parts of kyubi-security that move to kyubi-cert. process-storage.toml and parquet-readings.toml are **not** the last ones; every hit is classed below. (owner) Under the own-folder rule (section 6) a package's embeds of its own card folder are allowed; each row says whether it is still a fix.

| (owner-approved) Group | Hits (file:line) | Fix |
|---|---|---|
| (owner-approved) Owner fix 1 | kyubi-process src/storage.rs:17 (config/process-storage.toml) | File moves into crates/kyubi-process/ (above). |
| (owner-approved) Owner fix 2 | native-parquet src/lib.rs:144 (context/edge/parquet-readings.toml) | Host-side by `edge_schema` (section 4.3). |
| (owner-approved) Sparkplug path filter | kyubi-mqtt src/package.rs:153 (context/edge/sparkplug-paths.toml) | Host-side by `edge_schema` (section 4.4). |
| (owner-approved) kyubi-mqtt's model layout | kyubi-mqtt src/layout.rs:44, :160 (context/languages/sparkplug-b.json), :127, :148 (config/publication-layout.toml), :155 (config/quality-words.toml) | Moves into kyubi-sink-translate with the layout and payload building (section 5.2, kyubi-payload row). |
| (owner) Output's own card data, translation part: plant-model shaping | kyubi-kafka src/lib.rs:579 (formats.toml: `family = "json"` picks the write profile from context/formats that renders the record body), :587 (addressing.toml: message key from the record's `point_id` or `log_name`, topic from settings, Kafka's name rule); kyubi-mqtt src/kokonoe_topic.rs:345 (addressing.toml: the escape the CLR applies to plant identities filling topic levels); native-webhook src/lib.rs:222 (formats.toml, as Kafka's), :231 (addressing.toml, the escape for path parts filled from the record) | Still a fix. Each is read by `kyubi_clr::writer::Writer::selected` / `addressed` and says how plant data maps to the body and route, so it is host data: kyubi-sink-translate reads it from the card's folder and sends the finished `Message { bytes, route }`. The files stay in connectors/<card>/; the package's code that reads them moves host-side (the graph guard catches it through kyubi-clr; the scan alone would allow these embeds). |
| (owner) Output's own card data, translation part: the package's own transport settings | native-webhook src/lib.rs:54 (describe.toml: byte, `$ref`-depth, nesting and field limits for reading the receiver's own OpenAPI document), :68 (preview.toml: `shown_bytes` for showing the finished body in "Will send") | Allowed, no fix. Neither touches plant data: one bounds a read from the receiver, one bounds how many bytes of an already-rendered body are shown. Both are in native-webhook's own card folder. |
| (owner) Output's own card data, transport part (setup, credentials, delivery, versions, rating, policy, sql.toml, providers.toml, connection.toml) | kyubi-kafka src/lib.rs:26, :34, :42, :66, :351, :688; kyubi-mqtt src/package.rs:41, :43, :53, :66, :68, :95, :910 (all connectors/native-mqtt/, named by both MQTT cards); native-influxdb src/lib.rs:11-15, :58, src/main.rs:28; native-mysql src/lib.rs:10-15, src/main.rs:5; native-notify src/lib.rs:25-29, :58, src/provider.rs:67; native-parquet src/lib.rs:52 (the `document!` macro over connectors/native-parquet/); native-postgres src/lib.rs:8-13, src/main.rs:4; native-sqlserver src/lib.rs:9, :12-16, src/main.rs:29; native-webhook src/lib.rs:13-17, src/main.rs:15; native-write-suggest src/lib.rs:35-39, :62; sealed-link src/lib.rs:70, :77, :84, :92, :108, :124 | Allowed, no fix (67 hits). Each embeds its own card folder: the card there names the embedding crate. They stay embedded as today; section 4.1's "own data file" for SQL type names holds unchanged. |
| (owner) Cardless package's card files | template-sink src/lib.rs:45, :53, :61, :70, :90 (connectors/template-sink/: policy, delivery, versions, setup, rating) | Still a fix (5 hits). No card names template-sink (it is the starter-kit copy, kept out of the catalogue by having no card), so own(template-sink) is its crate folder. The five files move into crates/template-sink/ and are embedded from there; smoke.toml and stress.toml stay in connectors/template-sink/ (read by the smoke runner, not embedded). docs/adapter-starter-kit.md says a copy that becomes a real output adds its card.toml and may keep these files in either of its own folders. |
| (owner-approved) Output tests that embed outside | kyubi-kafka src/tests.rs:513 (its own formats.toml, fed to `kyubi_clr::writer`); kyubi-mqtt tests/it/installed.rs:329 (config/publication-layout.toml); native-webhook tests/it/typed_readings.rs:26, :28 (native-mqtt-in fixtures); sealed-link tests/link.rs:273 (config/nexo.toml) | Still a fix (5 hits). Move to the host conformance tests (section 6, dev-dependencies count); kyubi-kafka :513 tests the translation that moves host-side. (owner) kyubi-kafka src/tests.rs:661 (its own connection.toml) is allowed and stays. |
| (owner-approved) Output test reaching a helper's folder | native-webhook src/http_sql.rs:201 (crates/kyubi-sql-sink/layouts/default.toml, in `#[cfg(test)]`) | Takes the shipped layout through kyubi-sql-sink's own API (layout.rs:272 embeds it inside its own folder, which is allowed) instead of reaching into that folder. |
| (owner-approved) kyubi-sql-sink tests embedding the database outputs' card files | src (all inside `#[cfg(test)]`): current.rs:992; derive.rs:302; existing.rs:420; layout.rs:764, :815, :910; lib.rs:1597; profile.rs:1724-1726, :1887, :1899, :1920, :1996, :2118, :2173, :2283, :2339, :2393, :2473, :2555, :2588, :2621, :2682, :2770, :2777, :2783. tests/it: capabilities.rs:28; context_tables.rs:6, :179, :215, :232, :271; credential_metadata.rs:11-13; current_tables.rs:93; named_tables.rs:11, :15, :19, :23, :27; site_mapping.rs:82 | Still a fix (43 hits): kyubi-sql-sink is a shared helper no card names, so own(kyubi-sql-sink) is its crate folder only. Its own tests use a dialect fixture inside crates/kyubi-sql-sink/. (owner) The per-vendor checks move into the tests of the output whose card folder holds that sql.toml (native-postgres for postgres and timescaledb, native-mysql for mysql and mariadb, native-sqlserver), which may embed it; a check that needs host data goes to the host conformance tests instead. |
| (owner-approved) Crates that leave every output's closure (section 5.2) | kyubi-adapter-contract src/adapter_versions.rs:126, src/sample_reading.rs:184; kyubi-clr src/flags.rs:65, labels.rs:68, layout.rs:255, writer.rs:32, tests/it/contract.rs:26, :32, :34, :161, :191, :638, :657, :697, tests/it/languages.rs:9; kyubi-command-contract tests/it/old_layout.rs:12; kyubi-config src/appearance.rs:13, installed_sinks.rs:3, :5, :9, installed_sources.rs:16, :18, :845, lib.rs:10, :257, :266, packages.rs:989; kyubi-context src/kind_proposals.rs:13, language_fold.rs:138, mapping_prefill.rs:11, schema_pack.rs:645, shape.rs:218, tests/it/dictionary.rs:15, :144, :229, :306, :465, :1486, tests/it/kind_proposals.rs:14, :22, tests/it/naming_packs.rs:59, :130; kyubi-data-sql src/tests.rs:4, :5; kyubi-engine-api src/packages.rs:119, tests/it/web_contract.rs:988, :989, :991; kyubi-front-door src/fake.rs:61, fake_ask.rs:25, fake_data.rs:22, :24, fake_language.rs:6, :200, :268, fake_plant.rs:710, :3514, first_run_tests.rs:413, oidc/flow.rs:90, oidc/policy.rs:83, oidc/tests.rs:17, settings.rs:162; kyubi-nexo src/tests.rs:135; kyubi-output-mapping src/settings.rs:4; kyubi-payload src/topics.rs:57, wire.rs:24; kyubi-presentation src/arrow.rs:232; kyubi-rules-contract tests/rules_known_answers.rs:121, :179, :200, :214, :235, :272, :289, :311, :345, :370, :392, :416, :456, :475, :490, :505, :519, :526, :560; kyubi-schema-choices src/lib.rs:382, tests.rs:49; kyubi-security src/first_run.rs:550, tests/it/preparation.rs:69, :80, :167 (host part, not kyubi-cert); kyubi-sink-context src/publication.rs:43; kyubi-sink-process src/adapt.rs:197, :240, lib.rs:2243, :2343, tests/it/installed.rs:21, :43 (host half); kyubi-source-process src/pacing.rs:122, conformance/installed.rs:219, tests/it/session.rs:29, :40, :88, :113; native-mqtt-in src/package.rs:102-105, :113, :117, :121, :125, :129, :133, tests/it/subscribe.rs:861 | Each is in M or reached only through M or an output's dev-only test; it is host-side and leaves the closure when outputs take C_out and R_out and their model tests move host-side. Not changed by sink-v2. The scan proves they are gone from the closure. |

(owner) Counts: owner fixes 2; Sparkplug filter 1; kyubi-mqtt layout 5; card translation data 7 (5 plant-model shaping, 2 own transport settings); card transport data 72 (67 own card folder, 5 template-sink); output tests 6 (5 fix, kyubi-kafka :661 allowed); webhook helper test 1; kyubi-sql-sink tests 43; leaving the closure 116. Total 253.
(owner) Remaining fixes: 67 (owner fixes 2, Sparkplug filter 1, kyubi-mqtt layout 5, plant-model shaping 5, template-sink 5, output tests 5, webhook helper test 1, kyubi-sql-sink tests 43). Allowed under the own-folder rule: 70 (67 transport, 2 webhook settings, 1 kafka test). Leaving the closure, not changed by sink-v2: 116.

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
  - (owner-approved) Embedding a file from outside its own folder (section 6) in an output package, C_out, R_out or any workspace crate in an output's closure fails the static scan.
  - (owner) An output embedding another connector's card file fails the scan: native-postgres embedding connectors/native-mysql/sql.toml is a hit, while the same embed of connectors/native-timescaledb/sql.toml (a card that names native-postgres) passes.
  - (owner) A shared helper embedding any card file fails the scan: kyubi-sql-sink (no card names it) embedding connectors/native-postgres/sql.toml is a hit, also inside `#[cfg(test)]`.
  - (owner) The derivation is data: a planted `connectors/<new>/card.toml` naming a crate makes that folder the crate's own (its embed passes), and removing the card makes the same embed a hit, with no change to the scan's code.
- **InfluxDB cross-boundary round trip:** a workspace integration test encodes via native-influxdb and parses via kyubi-clr's read-only line reader.
  - (owner-approved) The encoder under test is the one moved from kyubi-sql-sink `Layout::influx_lines` (layout.rs:584) into native-influxdb (section 4.2).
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
