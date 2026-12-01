# Kyubi architecture map, read from the code (main at 0a2e8af2a, 2026-11-29)

This map was made by reading the code, not the design documents. It was reviewed against the code
by a separate reviewer on 2026-11-29 (verdict: accurate, with corrections); the corrections and
additions are folded in below. Paths are relative to the
repository root unless they start with a crate name, which means `crates/<crate>/...`. Every claim
cites a file and line, or a `Cargo.toml` dependency. "unverified" marks what could not be confirmed
by reading. Nothing was built or run. The dependency graph comes from
`cargo metadata --no-deps --offline` (132 packages, 48 of them carrying a binary).

Companion page: docs/designs/architecture.md (the owner's one-page view; the hole list is tasks/known-holes.md). This
map checks that page against the code; section 8 maps each risk to its hole numbers.

---

## 1. Processes and how they talk

### 1.1 The `kyubi` program (kyubi-bin)

- **Service host.** `kyubi-bin/src/main.rs:11-16` sends `kyubi service ...` to
  `kyubi_host::service::main` and `kyubi update ...` to `kyubi_host::update::main`.
  - Windows: the service starts `kyubi run --config <cfg>` as a child, with stdout and stderr
    piped to rotating logs. It uses std `Command`, not kyubi-process (`kyubi-host/src/service/windows.rs:213-221`).
  - macOS uses launchd through `launchctl` (`service/launchd.rs:64`). Linux uses a systemd unit
    installed by the packages (`service.rs:60`).
  - The updater `exec`s the active staged version on Unix (`kyubi-host/src/update.rs:478-487`).
- **Confined children.** The same binary re-enters as a confined child that parses untrusted
  workbooks and documents before anything else (`main.rs:17-26`). They are spawned through
  kyubi-sandbox (`kyubi-sandbox/src/lib.rs:101`, std `Command` with `env_clear`).
- **Roles are a closed, feature-gated list** (`main.rs:27-44`). The owners of record kinds are a
  hand-written chain (`main.rs:58-72`).
- **`kyubi run` is one process** (`kyubi-base/src/launch.rs:25-200`).
  - It prepares set-up, then runs `kyubi_collector::run::pipeline` (`launch.rs:177-181`).
  - Each role's `Service` runs as a tokio task in that process (`launch.rs:88-99`).
  - Only two roles have services:
    - screen: `Backend` and `Door` (`kyubi-role-screen/src/lib.rs:44-47`).
    - rules: `runtime::Host`, with the engine bus on its own OS thread (`kyubi-role-rules/src/lib.rs:28-30`, `runtime/host.rs:55-60`).
  - The other roles add commands:
    - central: `kyubi nexo ...` (`kyubi-role-central/src/lib.rs:23-80`) and `kyubi replica import`
      (`kyubi-role-central/src/lib.rs:88,143`), which imports acknowledged sealed evidence into a local replica;
    - rules: `kyubi standby status` / `take-over`, the warm standby's hand-over
      (`kyubi-role-rules/src/lib.rs:42-49`, `runtime/standby.rs:1-6`);
    - deploy, generate, exports, terminal and workbook.
  - The install profile decides which roles register: `install::profile()` with `profiles.toml`
    and the build's `KYUBI_PROFILE` (`kyubi-bin/src/main.rs:45-56`).
- **Outputs ("Kokonoe") run inside `kyubi run`.**
  - They are prepared at `kyubi-collector/src/run.rs:127-146` and started from the WAL writer (`run.rs:487-488`).
  - Each destination is a `kyubi_sink_process::Supervisor` driving one sink child (`run_kokonoe.rs:592`).
  - One output that cannot be built fails the whole run: "Kyubi Host could not be set up" (`run.rs:144`).

### 1.2 Child processes and pipes

- **One spawn mechanism:** `kyubi_process::ManagedChild::spawn` / `spawn_keeping` (`kyubi-process/src/lib.rs:179-258`).
  - It needs an absolute executable and clears the environment (`lib.rs:198`).
  - stdin and stdout are piped. stderr is discarded or a bounded tail is kept.
  - `kill_on_drop` is set, and a semaphore `Admission` caps how many children run (`lib.rs:100-120`).
- **Frames** are newline-delimited JSON, bounded, with secret-bearing buffers zeroized (`kyubi-process/src/framing.rs:1-2`).
- **Source protocol v3** (credential variant 4) (`kyubi-adapter-contract/src/adapter_source.rs:10,16,134-200`).
  - Operations: PeerVersions, Describe, Open, Browse, Read, StopIntake, SealedThrough, History,
    Validate, ReviewSetup, ConfirmSetup.
  - The package side is `kyubi-source-process/src/server.rs:200`.
- **Sink protocol `sink-v1`** (`kyubi-adapter-contract/src/adapter_sink.rs:11,154-230`).
  - Operations: PeerVersions, Validate, Open (log, settings, mappings), Deliver, Describe, Arrived, Preview.
  - Deliver carries sealed envelope bytes plus contract lines.
  - The package side is `kyubi-sink-process/src/server.rs:122`.
- **Write pipes:** `serve_driver` for write drivers and `serve_intake` for command intakes (`kyubi-write-process/src/package.rs:86,246`).
- **Package mains** are one call to `kyubi_package::main` (`kyubi-package/src/lib.rs:1-4`).
- **Users of ManagedChild:**
  - source host (`kyubi-source-process/src/lib.rs:270`)
  - sink host (`kyubi-sink-process/src/lib.rs:579-581`)
  - write host (`kyubi-write-process/src/host.rs:49`)
  - business plugin host (`kyubi-ingest-json/src/plugin_host.rs:134`)
  - Ask package (`kyubi-ask/src/package.rs:45`)
  - lease witness (`kyubi-lease/src/package.rs:114`)
  - update health probe (`kyubi-host/src/update/health.rs:64`)
- Bypasses are listed in section 4.7.

### 1.3 Every other binary

| Binary (crate) | Kind | Started by | Evidence |
|---|---|---|---|
| `kyubi-gateway` | write gateway, separate process | a person or script; nothing in `kyubi` starts it | `kyubi-gateway/src/main.rs:1` |
| `kyubi-broker` | site MQTT broker, "on the site's third machine" | a person | `kyubi-broker/src/main.rs:1-18` |
| `kyubi-broker-witness` | lease witness package | gateway, through kyubi-lease | `kyubi-broker/src/bin/witness.rs:1-3`, `kyubi-lease/src/package.rs:99-121` |
| `kyubi-command-inbox`, `kyubi-command-mqtt` | command intake children | gateway | `kyubi-command-inbox/src/main.rs:12` |
| `kyubi-opcua-write`, `kyubi-sparkplug-write`, `native-modbus-write`, `native-http-json-write`, `native-graphql-write`, `native-grpc-write`, `native-websocket-write` | write drivers | gateway | `serve_driver` in each `main.rs` |
| `native-{modbus,s7,cip,opcda}-read`, `native-bacnet`, `native-dnp3`, `native-melsec-mc`, `native-mtconnect`, `native-mqtt-in`, `native-sql-in`, `native-graphql`, `native-grpc`, `native-websocket`, `native-http-in`, `native-telegraf-in`, `kyubi-fins-adapter`, `kyubi-iec104-adapter`, `kyubi-opcua-adapter` (crate kyubi-connectors), `template-source` | source children | `kyubi run`, through `kyubi_base::package_factory` and `kyubi_source_process::Host::start` | `kyubi-base/src/lib.rs:66-91`, `kyubi-source-process/src/lib.rs:267` |
| `native-postgres`, `native-mysql`, `native-sqlserver`, `native-influxdb`, `native-webhook`, `native-parquet`, `kyubi-kafka-adapter`, `kyubi-mqtt-adapter`, `native-notify`, `native-write-suggest`, `sealed-link`, `template-sink` | sink children | Kokonoe, inside `kyubi run` | `kyubi_sink_process::server::serve` |
| `kyubi-cx-names`, `kyubi-l5x-names`, `kyubi-plcopen-names`, `template-names` | names packages (Browse) | collector names path | `kyubi-collector/src/names.rs:111,273` |
| `native-http-json`, `template-business` | one-shot business plugins | ingest-json plugin host | `kyubi-ingest-json/src/plugin_host.rs:1,134` |
| `native-clamav-scan` | scan package | sandbox | `kyubi-base/src/scan.rs:51,140` |
| `kyubi-context-bench` | offline benchmark | a person | `kyubi-context-bench/src/main.rs:1` |

Notes on the table:
- Package resolution and checksums happen in `kyubi_config::installed_sources::resolve_all`,
  called at `kyubi-collector/src/run.rs:165-171`.
- Package kinds are Signals, Business, Sink, Names, Write, Intake and Scan (`kyubi-adapter-contract/src/adapter.rs:152-169`).

### 1.4 Ports, external services, files

| Listener or client | Address | Evidence |
|---|---|---|
| Front door and embedded web app | 127.0.0.1:9470 by default; a non-loopback address needs TLS and login | `config/front-door.toml:5`, `kyubi-front-door/src/settings.rs:181`, `server.rs:236`, `web.rs:1-9` |
| Nexo front door (`kyubi nexo`) | 0.0.0.0:443 by default | `config/nexo.toml:34`, `kyubi-role-central/src/nexo.rs:162,296` |
| Site broker | `listen` from broker.toml, no default | `kyubi-broker/src/settings.rs:11`, `server.rs:97` |
| Business ingress | from the profile | `kyubi-collector/src/run_business.rs:91` |
| Push sources | their own `listen` setting; port 0 refused | `kyubi-push-source/src/lib.rs:154-159` |
| Local Ask (llama-server) | client only, 127.0.0.1:8080 | `connectors/ask-local/provider.toml:7`, `kyubi-ask/src/http.rs:3` |

- **llama-server is never spawned by Kyubi.** A person starts it (`config/ask-setup.toml:15`).
- **`config/web.toml`** (`port = 0`) is dead config: nothing in the code reads it; the only
  reference is the CI path list (`.github/affected.toml:275`). Its session lifetime, timeouts and
  other values have no effect.

Files owned by `kyubi run`:

| What | Where | Evidence |
|---|---|---|
| State folder | `[edge] state_dir`, else the log's folder | `kyubi-collector/src/state.rs:45-55` |
| Raw log | `data/raw` | `kyubi-collector/src/channels.rs:50` |
| Rules log and health log | `rules/`, `rules/health` | `kyubi-role-rules/src/runtime/host.rs:24-26,301` |
| Definitions log | beside the store | `kyubi-collector/src/definitions_log.rs:1-2` |
| Output positions | `state/kokonoe/positions` | `kyubi-collector/src/run_kokonoe.rs:19,76-77` |
| Output contracts | `state/kokonoe/output-contracts/<output>.json` | `kyubi-collector/src/output_contracts.rs:11-20` |
| Secret store and `store.key` | `state/secrets`; the path is built in three places | `kyubi-base/src/secrets.rs:14,26`, `kyubi-role-screen/src/ask_setup.rs:115-116`, `kyubi-collector/src/at_rest.rs:60`, `kyubi-security/src/secret_store.rs:14` |
| At-rest key ring | `state/keyring.json`, beside the encrypted log; its master key lives in `state/secrets/store.key` | `kyubi-collector/src/at_rest.rs:54-60` |
| Gateway write log | `LogId::write(edge)` | `kyubi-gateway/src/runtime.rs:166-174` |

### 1.5 Nexo, the cloud replica, and SCADA tools

- **sealed-link** is a sink package that only connects outward (`sealed-link/src/lib.rs:1`).
  - It requires https on port 443 unless the endpoint is local (`lib.rs:143-149`).
  - It posts `engine_api::link::Request` to Nexo's `/v1/link` (`lib.rs:208,259`; `kyubi-front-door/src/server.rs:472`).
- **Nexo** wraps a front-door Engine around `kyubi_nexo::Service` and stores verified copies as WAL
  (`kyubi-role-central/src/nexo.rs:72`, `kyubi-nexo/src/lib.rs:10`).
- **Warm standby and replica.** The Nexo copy is imported with `kyubi replica import`
  (`kyubi-role-central/src/lib.rs:88,143`); `kyubi standby take-over` moves the site to the standby
  box (`kyubi-role-rules/src/lib.rs:42-49`). Take-over is manual only. The gateway sends its lease
  fence with each write; how the fence reaches a standby gateway: unverified.
- **FUXA, Ignition and Grafana have no live connection to Kyubi.**
  - `kyubi generate` writes pack files (`kyubi-role-generate/src/lib.rs:1-4`).
  - Kyubi reads their exports back as evidence (`kyubi-documents/src/scada.rs:361-394`).
  - Deploy starters are Grafana and TimescaleDB, brought up by `docker compose` (`kyubi-role-deploy/src/bundle.rs:223`).
  - Live values reaching FUXA through the MQTT output and the broker: unverified.

```mermaid
flowchart LR
  subgraph Box["Edge box"]
    SVC["Service manager<br/>WinSvc / systemd / launchd"]
    subgraph RUN["kyubi run (one process)"]
      COL["Collector pipeline"]
      RAW[("Raw log (WAL)")]
      DEF[("Definitions log")]
      BUS["Rules thread: engine bus<br/>Health, Rules, Formula"]
      RLOG[("Rules log")]
      KOK["Kokonoe: sink supervisors"]
      DOOR["Front door :9470<br/>+ embedded web app"]
    end
    SRC["Source children<br/>native-*, opcua, fins, iec104, mqtt-in"]
    SNK["Sink children<br/>postgres, mysql, sqlserver, influx,<br/>kafka, mqtt, webhook, parquet,<br/>notify, write-suggest"]
    LINK["sealed-link (sink child)"]
    SBX["Confined children<br/>workbook, document, clamav"]
    INBOX[/"write inbox folder"/]
    GW["kyubi-gateway (separate)"]
    INT["Intake children<br/>command-inbox, command-mqtt"]
    DRV["Write drivers<br/>modbus, opcua, sparkplug, http"]
    WLOG[("Write log")]
    WIT["broker-witness"]
  end
  BRK["kyubi-broker (third machine)"]
  LLM["llama-server :8080 (person starts)"]
  NEXO["kyubi nexo :443<br/>copies WAL"]
  PLC["PLCs and devices"]
  PBRK["Plant MQTT broker"]
  DB[("Databases, Kafka, Influx")]
  SCADA["FUXA / Ignition / Grafana<br/>(generated files, compose)"]
  WEB["Browser"]
  ASKC["Cloud Ask providers<br/>(plant context leaves the box)"]
  BIZ["ERP / CMMS / CRM"]
  CHAT["Teams / Slack / webhook"]
  STBY["Standby box<br/>replica import, take-over"]
  PROF["Install profile<br/>picks roles"]

  SVC -->|child / exec| RUN
  RUN -->|stdio NDJSON source-v3| SRC
  PLC --> SRC
  PBRK --> SRC
  SRC --> COL --> RAW
  RAW --> BUS
  DEF --> BUS
  BUS --> RLOG
  RAW --> KOK
  RLOG --> KOK
  KOK -->|stdio sink-v1, sealed envelopes| SNK
  KOK --> LINK
  SNK --> DB
  SNK --> PBRK
  LINK -->|HTTPS /v1/link| NEXO
  RUN -->|stdin bytes| SBX
  WEB -->|HTTP /v1| DOOR
  DOOR -->|HTTP| LLM
  DOOR --> INBOX
  SNK -.->|write-suggest| INBOX
  INBOX --> INT --> GW --> DRV --> PLC
  GW --> WLOG
  GW -->|stdio| WIT -->|MQTT lease| BRK
  RUN -.->|kyubi generate / deploy| SCADA
  DOOR -->|HTTPS| ASKC
  BIZ -->|business ingress| COL
  GW -->|business worker| BIZ
  SNK -->|native-notify| CHAT
  SNK -->|MQTT output| BRK
  NEXO -->|replica import| STBY
  STBY -.->|take-over, fence| GW
  PROF -.-> RUN
```

---

## 2. Data path

1. **Read and decode, inside the source child.**
   - The package (for example native-modbus-read or the OPC UA adapter in kyubi-connectors)
     reads the device and decodes the wire.
   - It turns the value into the sealed payload with `kyubi_clr::seal::seal` / `wire_sample`
     (`kyubi-clr/src/seal.rs:1-3,44,140`: "the one place a wire value becomes the sealed payload").
   - It answers `Read` with `WireEvent::Reading`.
   - The exceptions that decode themselves are in section 4.1.
2. **Host side.**
   - `kyubi_source_process::Session::read_events` (`kyubi-source-process/src/lib.rs:1039`) feeds
     `ProcessSource::run` (`source.rs:788,866`).
   - That produces `SourceEvent::Reading(RawReading{payload, t_wall, t_mono, t_origin, source_quality})`
     plus a position token (`source.rs:544-587`).
3. **Seal.**
   - `kyubi_collector::run::feed` (`run.rs:760`) passes readings over an mpsc channel to `seal` (`run.rs:941`).
   - `append` (`run.rs:1159`) calls `kyubi_wal::WalWriter<Sealing>::append` (`run.rs:1175`). The
     log is encrypted at rest (`run.rs:389`).
   - The source is then acknowledged with `Session::sealed_through(token)` (`kyubi-source-process/src/lib.rs:992`).
   - Record kinds are listed in `kyubi-core/src/record.rs:134-174` and `config/kinds.toml`.
   - **The one observed data loss is here (hole 57).** On the plant (2026-11-29 20:09) the disk
     filled; the log task panicked on "failed printing to stderr: No space left on device" and the
     host stopped; about 1.5 minutes of live readings were not collected. Nothing pauses intake on a
     full disk.
4. **Model and context.**
   - People's definitions go to the mapping store and the definitions log (`kyubi-collector/src/definitions_log.rs:138`).
   - Names packages send Browse proposals into mapping review (`kyubi-names/src/lib.rs:1-4`, `kyubi-collector/src/names.rs`).
   - `kyubi_context::ChannelMapping` rows go to each sink at `Open{mappings}` (`kyubi-adapter-contract/src/adapter_sink.rs:163-169`).
   - Rules build their own `SiteModel` (`kyubi-role-rules/src/runtime/model.rs`).
5. **Rules.**
   - `kyubi-role-rules` `runtime::Host` creates `kyubi_engine::Bus::new()` (`host.rs:294`).
   - It registers HealthEngine as governor (`host.rs:306-317`), then
     `RulesEngine::new(raw log, definitions log)` (`host.rs:286-293,319`).
   - FormulaEngine is added only when the site binds formulas (`host.rs:322`).
   - The bus API is register / govern / start / step / look / stop (`kyubi-engine/src/lib.rs:343-627`).
   - Results are sealed in the rules log (`host.rs:221`).
6. **Outputs.**
   - The Kokonoe `Destination` (`run_kokonoe.rs:27`) runs `Supervisor::run` (`kyubi-sink-process/src/supervise.rs:115`).
   - `Host::check` applies the contract gate (`kyubi-sink-process/src/lib.rs:426`, `kyubi-collector/src/output_contracts.rs:29`).
   - `ProcessSink::deliver` sends envelopes and contract lines (`kyubi-sink-process/src/lib.rs:886`).
   - The package decodes the envelopes and encodes them itself, with kyubi-sink-context
     (`kyubi-sink-context/src/lib.rs:1-3`) and/or the kyubi-sql-sink layouts (section 4.5).
   - The output map types are in `kyubi-output-mapping/src/lib.rs:1-12`.
7. **Writes.** Only the inbox route is traced:
   1. A rule's `suggest_write` is sealed.
   2. The native-write-suggest sink drops a request file in the gateway inbox (`native-write-suggest/src/lib.rs:1-6`).
   3. A person's approval goes through `POST /v1/writes/apply` (`kyubi-front-door/src/server.rs:899-903`),
      and `kyubi-role-screen/src/front_door_writes.rs:161-170` writes an `InboxCommand` file.
   4. `kyubi-command-inbox` reads the folder (`lib.rs:107-130`) and hands it to `WriteHost::next` (`kyubi-write-process/src/host.rs:356`).
   5. The gateway's `runtime::intake` (`kyubi-gateway/src/runtime.rs:314`) checks the lease and limits (`:667`).
   6. The driver child does one attempt and a read-back.
   7. The outcome is sealed by `CommandCoordinator<WalWriter<Sealing>>` (`runtime.rs:23,166-174`).
   8. Screens read it back (`kyubi-screen-reads/src/writes.rs`). How that crate reaches the
      gateway's log on disk: unverified.
8. **Standby and replica.** sealed-link copies the log to Nexo; `kyubi replica import` brings the
   acknowledged copy to another box; `kyubi standby take-over` hands the site over by hand; the
   gateway sends its fence with each write so a PLC can refuse a stale writer.
9. **Business.**
   - With `--business-ingress`, an HTTP listener runs inside the collector and feeds the raw writer
     (`kyubi-collector/src/run_business.rs:1,91`, `run.rs:465-476` calls `kyubi_ingest_json::server::serve`).
   - Business writes go through the gateway's `business_worker` (`kyubi-gateway/src/business_worker.rs`).

```mermaid
flowchart TB
  P["Plant signal"] --> DEC["package decode<br/>kyubi_clr::seal::wire_sample"]
  DEC -->|"WireEvent::Reading (source-v3)"| SES["kyubi_source_process::Session::read_events<br/>ProcessSource::run"]
  SES -->|"SourceEvent::Reading(RawReading)"| FEED["kyubi_collector::run::feed"]
  FEED --> SEAL["run::seal / append"]
  SEAL --> WAL[("kyubi_wal::WalWriter::append<br/>raw log, encrypted at rest")]
  SEAL -.->|sealed_through ack| SES
  DEFS[("definitions log<br/>+ mapping store")] --> BUS
  WAL --> BUS["kyubi_engine::Bus<br/>HealthEngine, RulesEngine, FormulaEngine"]
  BUS --> RL[("rules log")]
  WAL --> SUP["kyubi_sink_process::Supervisor::run"]
  RL --> SUP
  CON[/"output contracts (JSON files)<br/>+ context/edge/*.toml"/] --> GATE
  SUP --> GATE["Host::check<br/>output_contracts::check"]
  GATE --> DEL["ProcessSink::deliver (sink-v1)"]
  DEL --> PKG["sink package encodes itself<br/>kyubi-sink-context / kyubi-sql-sink layout"]
  PKG --> TGT["database / Kafka / MQTT / file / Nexo"]
  RL --> WS["native-write-suggest"]
  WS --> IN[/"gateway inbox"/]
  UI["Front door /v1/writes/apply"] --> IN
  IN --> CI["kyubi-command-inbox"]
  CI --> GWI["kyubi_gateway::runtime::intake<br/>lease + limits"]
  GWI --> DRV["serve_driver child"]
  DRV --> PLC["PLC write + read-back"]
  PLC --> WL[("write log<br/>CommandCoordinator")]
  WL --> SR["kyubi-screen-reads"] --> WEB["web screens"]
```

---

## 3. Crate layers

### 3.1 Layers by what each crate depends on (production edges)

| Layer | Crates | What defines the layer |
|---|---|---|
| L0 leaves | kyubi-core, kyubi-credentials, kyubi-fs, kyubi-strict, kyubi-retry, kyubi-package, kyubi-templates, kyubi-drawing, kyubi-decisions, kyubi-http-authorization, kyubi-websocket-framing | no workspace dependency (cargo metadata) |
| L1 contracts and ports | adapter-, observation-, context-, command-, history-, rules-, lease-contract; kyubi-engine-api; kyubi-engine (the bus) | depend on core (and credentials); lease-contract alone depends on kyubi-process |
| L2 core libraries | process, security, wal, config, presentation, clr, context, profiler, expr, rules-lang, sandbox, payload, syntax, protocol, sparkplug, opcua-common | infrastructure and model |
| L3 adapter support | source-process, sink-process, write-process, plant-source, push-source, http-common, http-sink, sink-context, sql-sink, ingest-json, business, integration, names | hosts and generic readers and writers |
| L4 engines and features | collector, rules-engine, formula, health, front-door, nexo, generator, documents, learning, context-hub, screen-reads, trend, data-sql, schema-choices, output-mapping, history, command, lease, promotion, register-map, mapping-csv/xlsx, ask, tui, parquet | features used by roles |
| L5 composition | kyubi-base, kyubi-role-* (8) | build the program |
| L6 binaries | kyubi-bin, broker, gateway, command-inbox/-mqtt, all native-*, kyubi-fins/-iec104/-kafka/-mqtt/-connectors, opcua-write, sparkplug-write, *-names, template-*, sealed-link, context-bench | have `[[bin]]` |
| Test support | `test-support` features in kyubi-base, -collector, -config, -sql-sink, -ingest-json; fixtures shared by `#[path]` / `include_str!` (section 7.1) | dev only |

kyubi-bin builds its roles from features. All eight are on by default
(`crates/kyubi-bin/Cargo.toml` features: default = screen, central, rules, exports, workbook,
terminal, deploy, generate).

```mermaid
flowchart BT
  L0["L0 leaves<br/>core, credentials, fs, strict, retry, package"]
  L1["L1 contracts and ports<br/>*-contract, engine-api, engine bus"]
  L2["L2 core libraries<br/>process, security, wal, config, clr, context"]
  L3["L3 adapter support<br/>source/sink/write-process, plant/push-source,<br/>http-common, sink-context, sql-sink"]
  L4["L4 engines and features<br/>collector, rules-engine, front-door, nexo,<br/>documents, generator, learning"]
  L5["L5 composition<br/>kyubi-base, kyubi-role-*"]
  L6A["L6 adapter binaries<br/>native-*, fins, iec104, kafka, mqtt, opcua"]
  L6B["L6 program binaries<br/>kyubi-bin, gateway, broker"]
  L1 --> L0
  L2 --> L1
  L3 --> L2
  L4 --> L3
  L5 --> L4
  L6B --> L5
  L6A --> L3
  L6B -.->|gateway, broker| L3
  L4 -. "violations (7.2)" .-> L6A
  L5 -. "role-screen include_str, role-generate" .-> L3
```

The allowed direction is downward only. Adapter binaries (L6A) may use L0-L3 but never L4 or L5.
The dotted lines are the violations listed in section 7.

### 3.2 What the guard (`crates/kyubi-connectors/tests/it/architecture.rs`) actually enforces

The guard reads `cargo metadata` with resolve (`:256`) and counts normal dependencies, leaving out
optional `test-support`-only ones (`:303-317`).

- **Classification is opt-in data** in each crate's `[package.metadata.kyubi]`: `package`, `role`,
  `family`, `engine` (`:269-286`, `:2129`, `:2171`). Beside it sit hardcoded crate lists:
  - `CORE_FAMILY` with four tiers (`:31-44`)
  - `GENERIC` (19 crates, `:158-178`), `INFRASTRUCTURE` (4, `:180`), `NEW` (34, `:181-221`)
  - `ADAPTERS` (12, `:222-235`). It includes non-adapters: kyubi-wal, kyubi-source-process,
    kyubi-tui, kyubi-mapping-csv/xlsx and kyubi-parquet.
  - `workspace_has_the_expected_crates` (`:404-452`) asserts the exact set of non-package,
    non-role crates, so every new library edits the guard.
- **Dependency rules:**
  - Core depends on nothing (`:455`).
  - Fixed dependency sets are asserted for integration, process, strict, context, names,
    sink-process, config, security, command, opcua-common, the command intakes, opcua-write,
    templates, drawing, decisions and sandbox (`:463-1061`). kyubi-clr may use only
    {core, context, process, fs} (`:789`).
  - Adapter crates are limited to {core, clr, protocol tiers, package}, plus a hand-written
    exception per crate (`:510-575`). For example, kyubi-mqtt may use fs, context, payload,
    process, sink-process, sink-context and security (`:546-556`).
  - Installed packages are limited to a fixed set of ports (`:578-658`), which includes
    `SINK_DATA` = kyubi-sql-sink (`:598`).
  - GENERIC, core-family and role crates use no protocol, codec, package or family crate. This
    checks **direct** dependencies only (`:735-765`).
  - Nothing depends on an executable crate (`:768`).
  - `BANNED_IN_CORE` (tokio, rusqlite, axum, reqwest and others) applies to the core family's
    whole tree (`:239-254`, `:801`).
  - Only the base, collector, host, gateway, bench and the roles may use anyhow (`:815`).
  - Roles never depend on each other; only bin depends on roles (`:842`).
  - Adapters and bin never reach kyubi-command (`:954`).
  - The host does not reach the base or the roles (`:1124`).
  - No dependency cycles (`:1333`).
  - Infrastructure hosts use no feature crate except the 15 `SPOKEN_CONTRACTS` pairs (`:1645-1742`).
  - Bin does not depend on wal, source-process, sink-process or process (`:1835`).
  - Engines must depend on kyubi-engine and on no other engine (`:2136`, `:2178`).
- **Text rules:**
  - core keeps 21 modules and stays under 6,100 lines (`:54`, `:126`, `:1226`)
  - kind codes are unique and owned by their crate (`:1452`, `:1495`)
  - re-exports and process-wide statics can only shrink (`:1554-1641`, `:2608`)
  - only kyubi-clr builds `WireSample` (`:2229-2260`)
  - `OWN_START_UP` lists six packages with their own runtime (`:2270`)
  - one safe-save, one calendar and one hex (`:2313`)
  - `COPIED_FILES` accepts four near-copies (`:2733`)
  - `DETACHED_SPAWNS` lists eight files (`:2784`)
  - no vendor profile name in the `kyubi-http*` crates (`:3297-3360`)
  - no document `Kind::` in eight model files (`:3362-3417`)
- **Other guards:**
  - `crates/kyubi-core/tests/it/adapter_agnostic.rs:17-111` scans production `.rs` literals and
    identifiers for vendor and protocol words (`:20-23`). It bans "influxdb" but not "influx",
    and does not scan comments or `.toml` files.
  - `crates/kyubi-generator/tests/it/architecture.rs:125` bans pack words in the generator.

**What the guard cannot see:**
1. `include_str!` reaches into another crate's files (role-screen into sql-sink, section 7.1).
2. Transitive edges are not checked: the guard reads direct dependencies only. (The example first
   given here, front-door to http-authorization, is a direct edge, `kyubi-front-door/Cargo.toml:31`;
   it passes because kyubi-front-door is not in the GENERIC list, `architecture.rs:158-178`, a
   coverage gap in which crates the rule names.)
3. Engines without metadata. kyubi-health implements the bus `Engine` (`kyubi-health/src/engine.rs:113`)
   without `engine` metadata. kyubi-formula is marked `"library"` but implements `Engine`
   (`kyubi-formula/src/bus.rs:94`). Only kyubi-rules-engine is marked `engine = true`.
4. Crate size and fan-out.
5. The guard protects only when it runs. It lives inside the OPC UA adapter's test folder, and
   CI is out of minutes (hole 27).
6. Stale metadata: `crates/kyubi-core/Cargo.toml:42-43` defers `src/command.rs`, which no longer
   exists, and the `pending = "WANT #4"` keys (`kyubi-gateway/Cargo.toml:57-58`,
   `kyubi-command/Cargo.toml:28-29`) have no reader.

### 3.3 Fan-in hubs (production edges, test-support-only edges left out)

| Crate | Dependants | Holds |
|---|---|---|
| kyubi-core | 107 | domain types (channels, readings, gaps, records, envelopes, hash chain, alarms), port traits, `PayloadEncoding`, `Decoder`/`Encoder`, `kinds` (`kyubi-core/src/lib.rs:1-4,48-86`); 8,001 lines |
| kyubi-adapter-contract | 82 | source, sink, write and scan protocols, capabilities, configuration, set-up, versions, `HostSecrets` (`lib.rs:1-30`, `adapter_write.rs:97`) |
| kyubi-fs | 52 | protected publication (rename and fsync), bounded file admission, calendar, hex, `PinnedText` (`lib.rs:1-4,204-616`) |
| kyubi-credentials | 45 | `CredentialProvider` port, `SecretValue` (zeroized); "no environment, filesystem or protocol I/O" (`lib.rs:1`) |
| kyubi-process | 41 | `ManagedChild`, framing, JSON frames, data pins, health (`lib.rs:9-342`) |
| kyubi-package | 28 | the shared package `main` and manifest (`lib.rs:1-4`) |
| kyubi-source-process | 21 | source host and package server (`lib.rs:1-20`) |
| kyubi-security | 20 | certificates, credential resolver, keyring, secret store, release keys (`lib.rs:2-9`) |
| kyubi-clr | 20 | flags, influx_line, labels, layout, profile, proof, seal, table (`lib.rs:4-24`) |
| kyubi-sink-process | 17 | sink host: supervisor, ledger, positions, preview, contract gate (`lib.rs:2-43`) |
| kyubi-context-contract | 16 | context snapshots, mapping changes, access audit (`lib.rs:1-21`) |
| kyubi-context | 15 | schema and mapping driven by packs, dictionary, naming packs; 16,702 lines (`lib.rs:4-46`) |

The composition crates with the largest fan-out are:
- kyubi-role-screen: 32 dependencies, 29,881 lines.
- kyubi-collector: 24 dependencies, 23,083 lines.
- kyubi-base: 24 dependencies, 16,793 lines.
- kyubi-role-rules and kyubi-bin: 23 dependencies each.

---

## 4. Shared parts: used or bypassed

### 4.1 Wire languages (kyubi-clr)

**Inputs that use it:**
- kyubi-connectors OPC UA (`opcua/language.rs`, `opcua/mapping.rs`)
- kyubi-fins, kyubi-iec104
- kyubi-plant-source (`lib.rs:39-67,240`), kyubi-push-source (`lib.rs:488`)
- kyubi-http-common (`package.rs:15,44,110`), native-http-in (`translation.rs:4-75`)
- native-mqtt-in (`language.rs:6-196`, `package.rs:613-646`, `sparkplug_in.rs:7-8,115,358`)
- native-modbus-read, -s7-read, -cip-read, -opcda-read, -dnp3, -bacnet, -melsec-mc,
  -mtconnect, -grpc, -telegraf-in, template-source (Cargo.toml `kyubi-clr` lines)

**Partly:** native-sql-in uses kyubi-clr only for quality flags (`lib.rs:161`,
`profile.rs:280`). It maps rows to values in its own `profile.rs`.

**Bypassed:**
- **native-http-json** decodes through kyubi-ingest-json's own JSON projection (`mapping.rs`).
  Neither crate depends on kyubi-clr.
- **kyubi-sparkplug** decodes protobuf with its own codec (`proto.rs`). kyubi-clr is only its
  dev-dependency (`kyubi-sparkplug/Cargo.toml:17-19`). The same holds for kyubi-generator,
  kyubi-rules-lang and kyubi-mapping-xlsx.
- **Every output.** No output crate depends on kyubi-clr: kyubi-sql-sink, kyubi-kafka,
  kyubi-mqtt, native-influxdb, native-webhook, native-parquet, native-notify and sealed-link
  each encode themselves. The architecture page says MQTT is "moving onto" kyubi-clr
  (`docs/designs/architecture.md:34`); for the output side that has not started.
- **Kafka** sends the raw sealed envelope for readings and gaps (`kyubi-kafka/src/lib.rs:384-389`).
  It uses kyubi-sink-context's Layout only for context snapshots (`:373-382`).

**Format notions: four closed enums** (section 5.1).

**`payload_shape`:** validated at `kyubi-adapter-contract/src/adapter_versions.rs:263-277` and
offered on the set-up form at `:292`. No encoder reads it. The `layout` setting picks the body
instead (`native-influxdb/src/lib.rs:63,78`; `native-webhook/src/lib.rs:66,77`, `http_sql.rs:98`).
The same-named `kyubi-source-process/src/lib.rs:1256` is an unrelated byte check.

### 4.2 Credentials and secrets

- **The port** is kyubi-credentials (`lib.rs:4`). The one full composition, environment plus the
  `kyubi:` store, is `kyubi-base/src/secrets.rs:24-38`.
- **Environment-only resolvers.** A `kyubi:` reference written by the set-up form cannot resolve in:
  - kyubi-gateway (`src/main.rs:50`, `Resolver::environment()`)
  - native-http-json (`main.rs:24,225`)
  - template-business (`main.rs:82`)
- **Port bypassed entirely:**
  - kyubi-broker reads `std::env::var` directly (`kyubi-broker/src/lib.rs:28-38`; it depends only on fs and lease-contract).
  - native-mqtt-in `secret()` (`src/main.rs:74-84`).
  - kyubi-iec104 reads its security policy from the environment (`src/package.rs:82`).
  - kyubi-sql-sink `from_env` (`src/names_walk.rs:237`).
- **Non-secret settings read from the environment:**
  - kyubi-source-process (`package.rs:93`), kyubi-connectors (`opcua/package.rs:105`)
  - kyubi-sql-sink site name (`lib.rs:80`), kyubi-sink-process (`sent.rs:42`)
  - native-notify (`lib.rs:327,331`), native-write-suggest (`lib.rs:284,288`)
  - native-clamav-scan (`main.rs:21`), kyubi-host (`update/settings.rs:95`)
  - kyubi-process (`health.rs:42-43`, `data.rs:8,15`)
- **`HostSecrets`** is a plain `BTreeMap<String,String>`, not zeroized
  (`kyubi-adapter-contract/src/adapter_write.rs:97`). It is built only at `kyubi-gateway/src/config.rs:532`.
- **The secret store** keeps `store.key` in the same folder as the ciphertext
  (`kyubi-security/src/secret_store.rs:14,72-88`). It is opened from `kyubi-base/src/secrets.rs`,
  `kyubi-role-screen/src/ask_setup.rs` and `kyubi-collector/src/at_rest.rs:60`, each building the
  path itself.
- **A missing `store.key` is silently replaced** with a new key (`secret_store.rs:82-83`); the old
  store and the at-rest log then need the recovery key.
- **The at-rest log key falls to one folder copy.** `keyring.json` and the master key in
  `secrets/store.key` both sit in the state folder next to the encrypted log
  (`kyubi-collector/src/at_rest.rs:54-60`).
- **Ask providers are embedded at compile time**, and the credential line is patched by text
  replace (`kyubi-role-screen/src/ask_setup.rs:15-21`).
- **Hole 56's citation does not match the code.** `kyubi-role-deploy/src/bundle.rs:206-219` only
  checks that operator-supplied secret files exist; it writes nothing.

### 4.3 Sealing and the definitions log

- **The log:** `kyubi-collector/src/definitions_log.rs:1-24` (`Writing::definitions`, one writer per process).
- **Used by:**
  - rules (`kyubi-role-rules` book.rs)
  - custom schemas (`kyubi-collector/src/output_schemas.rs:1-3`: "never a file")
  - learning (`learning_log.rs`)
  - screen set-up (`kyubi-role-screen/src/front_door.rs`, `front_door_ask.rs`)
  - the base (`kyubi-base/src/role.rs`, `launch.rs`)
- **Bypassed by signed output contracts.** They are plain JSON files, overwritten in place by
  `kyubi_fs::save(folder/<output>.json)` (`kyubi-role-screen/src/front_door_output_fit.rs:602-631`),
  and read back from `state/kokonoe/output-contracts` (`kyubi-collector/src/output_contracts.rs:11-20,87-90`).
  - So there is no sealed history of who signed which map, and an old contract is overwritten.
  - Hole 54 assumes contracts live in the definitions log; they do not.
- **Bypassed by edge schemas.** They are read from `context/edge/*.toml` at run time
  (`output_contracts.rs:74-81`), with no digest (hole 53).
- **Bypassed by link approvals.** They rewrite a file (hole 10; code path not re-read here, unverified).

### 4.4 Output contracts, edge schemas, describe

- `context/edge/` holds 11 schemas: company-tags, iec-81346, influx-series, kafka-json,
  opcua-tree, openmaint-cmdbuild, parquet-readings, sparkplug-paths, sql-context, uns-isa95,
  webhook-json.
- `Delivery::describe` defaults to `Ok(None)` (`kyubi-sink-process/src/lib.rs:187-193`).
- **Only two outputs implement it:**
  - kyubi-sql-sink (`profile.rs:738-760`, through `existing.rs:388`)
  - kyubi-mqtt (`package.rs:614`, `main.rs:143`)
- kyubi-kafka, native-influxdb, native-parquet and native-webhook's own Delivery do not (hole 49).
  Whether webhook's `HttpDatabase` backend path describes its target: unverified.
- The gate is called at `kyubi-collector/src/run_kokonoe.rs:277-282`.

### 4.5 Layouts (kyubi-sql-sink used by outputs that are not SQL)

- **`kyubi_sql_sink::layout::Layout` + `mapped`** (`central-fields.toml`, read at `mapped.rs:9`). Non-SQL users:
  - native-influxdb (`lib.rs:7-152`: credential, failure, site name, `Row::from_envelope`, `mapped::apply`, preview)
  - native-webhook (`lib.rs:9-140`, `http_sql.rs:6-201`; `main.rs:3-13` runs `profile::backend::<HttpDatabase>`)
  - native-notify (`lib.rs:24`) and native-write-suggest (`lib.rs:33`), through `kyubi_sql_sink::Documents`
  - kyubi-role-generate (`output_layout.rs:6,58-70`). It matches `style == "series"`, calls
    `.influx_roles()` and hardcodes column names.
  - kyubi-role-rules, test only (`Cargo.toml:49`)
- **Line protocol encoding lives in the SQL crate** (`kyubi-sql-sink/src/layout.rs:80,91-112,303,544-571`).
  A copy of its tokenising sits in the sink host's preview (`kyubi-sink-process/src/preview.rs:74-85`).
- **Other layout types:**
  - `kyubi_sink_context::publication::Layout` (kyubi-kafka `lib.rs:110,296`; kyubi-mqtt `package.rs:163`)
  - `kyubi_mqtt::layout::Layout` (`layout.rs`, `main.rs:67`)
  - `kyubi_clr::layout::Layouts` for binary inputs (`kyubi-plant-source/src/lib.rs:52`)

### 4.6 Settings and config loading

- **Two loaders each say they are the one:**
  - kyubi-strict, "the one loader for files a person edits" (`kyubi-strict/src/lib.rs:1`), with 10 users.
  - kyubi-config, a SQLite policy store (`lib.rs:4`, rusqlite at `Cargo.toml:17`) that embeds
    `config/runtime-defaults.toml` (`lib.rs:10`).
- **kyubi-collector has its own settings too:** `settings.rs` and `site_settings.rs` (embeds site-settings.json, `:7`).
- **About 60 crates parse TOML or JSON themselves** (`toml::from_str` / `serde_json::from_str` in
  `src`). The most are collector (11 files), role-screen (10), front-door (9), role-rules (7) and context (7).
- **26 crates embed `config/*.toml` at compile time**, each parsing its own copy (section 5.5).

### 4.7 Process spawning

- **kyubi-process is the shared spawner** (`ProcessSpec` at `lib.rs:76-86`; `env_clear` at `:198`).
- **"Pins" are data files pinned by digest, not executables** (`kyubi-process/src/data.rs:29,46`;
  manifest compare at `kyubi-source-process/src/package.rs:83-119`).
  - The executable is not re-hashed at spawn (`kyubi-process/src/lib.rs:172-198`; hole 38).
  - The lease witness has the same check-then-run gap (`kyubi-lease/src/package.rs:99-121`).
- **Bypasses:**
  - **`kyubi-base/src/business_preview.rs:246-247`** uses `tokio::process::Command::new(...)`
    with `.envs(launch.data_environment)` and no `env_clear`. The business package therefore
    inherits the whole parent environment, including any `env:` secrets, and takes no Admission slot.
    Every other package launch extends a cleared environment (`kyubi-base/src/lib.rs:106`,
    `kyubi-collector/src/run_kokonoe.rs:508`).
  - kyubi-role-deploy runs `docker compose` / `podman compose up -d` (`bundle.rs:222-227`).
  - kyubi-host runs the service managers (`update.rs:347,478`, `service/windows.rs:213`, `launchd.rs:64`).
  - kyubi-sandbox has its own spawn, which does clear the environment (`lib.rs:101-104`).
  - kyubi-role-screen runs `icacls` (`first_run.rs:164`).

### 4.8 Build budget tools

- `tools/build-budget.toml` is read by `tools/build_budget.py`.
- **Wired:** only the low-disk clean, `clean_if_low`, from `tools/build_setup.py:128` and
  `tools/affected.py:122`. `.github/workflows/check.yml:47-65` runs both.
- **Not wired:** `build_budget.py check` (the 8 GB target cap and the merge and release time
  limits, `:186-198`) and `tools/trim_target.py`. Their only callers are tests listed in
  `.github/affected.toml:21-29`, although `build_budget.py:3` says "and CI".
- Whether the mini runner's own scripts call them: unverified.

### 4.9 Ontology and dictionary

- **Two copies:**
  - `ontology/ont-001.json` is the source (Python tooling, `tools/seed_ontology/`).
  - `context/dictionary/ont-001.toml` says it is "Generated from ontology/ont-001.json".
  - Tests alone keep them equal (`crates/kyubi-context/tests/it/dictionary.rs:15,44`).
- **Runtime reads:**
  - `kyubi-collector/src/ontology.rs:87`, which `.expect`s the folder: a panic if it is missing.
  - `kyubi-collector/src/channels.rs:175,232`
  - parsed in `kyubi-context/src/dictionary_pack.rs:264`
  - the site copy in `kyubi-role-screen/src/front_door_revision.rs:171` and `front_door_setup.rs:342`
- `context/dictionary/ont-001-draft.toml` is named by no code. Whether the folder scan layers it
  in: unverified (`dictionary_pack.rs:502` handles `draft`).
- **Closed lists in code:**
  - `ConceptGroup` with four values (`kyubi-context/src/dictionary_ids.rs:6-15`; hole 3)
  - `RelationshipKind` {Inherits, Contains} (`kyubi-context-contract/src/context.rs:204-209`; hole 5)

### 4.10 Front door, engine API, engine bus

- **Only three engines are on the bus:** FormulaEngine (`kyubi-formula/src/bus.rs:94`),
  HealthEngine (`kyubi-health/src/engine.rs:113`) and RulesEngine (`kyubi-rules-engine/src/engine.rs:120`).
- **One bus**, built at `kyubi-role-rules/src/runtime/host.rs:294-334`.
- **Called directly from the screen role instead** (hole 1):
  - kyubi-learning (`front_door_learning.rs`, `front_door_learning_port.rs`, `front_door_reads.rs`)
  - kyubi-decisions (`front_door_links.rs`, `front_door_tags.rs`)
  - kyubi-context-hub (`front_door_hub.rs`)
- **The web app uses only `/v1` front-door routes** (`web/src/api/client.ts`, `firstRun.ts:30`).
  The one exception is a static `/visualisers/catalog.json` (`web/src/visualisers/catalogue.ts:7,15`).
  No bypass was found.

---

## 5. The same thing defined twice or more

| # | Thing | Locations |
|---|---|---|
| 5.1 | **Format notion (four closed enums)** | `kyubi-core/src/channel.rs:16` `PayloadEncoding` (14 codes; reused by `kyubi-clr/src/layout.rs:9,51,69`); `kyubi-clr/src/profile.rs:28` `Format` {Json, Csv, Text}; `kyubi-mqtt/src/package.rs:24` `Format` {Json, Sparkplug}; `native-websocket/src/lib.rs:31` {Json, Binary}. One output choice is held in two settings, `payload_shape` and `layout` (4.1) |
| 5.2 | **Byte payload decoded into a typed value** (canonical at `kyubi-core/src/channel.rs:69`) | `kyubi-mqtt/src/kokonoe_sparkplug.rs:864`, `kyubi-collector/src/log_view.rs:1032`, `kyubi-role-rules/src/runtime/trial.rs:76`, `kyubi-command-contract/src/command.rs:85,130`, `kyubi-connectors/src/opcua/mapping.rs:159`, `kyubi-sparkplug/src/lib.rs:175`, `kyubi-clr/src/sample.rs:78` |
| 5.3 | **SQL table shape** | edge schema `context/edge/sql-context.toml` against `kyubi-sql-sink/layouts/context.toml` and `layouts/default.toml` (embedded at `kyubi-sql-sink/src/layout.rs:264,266`). They are partly joined by `layout_column = true` (`sql-context.toml:33-36,70,84`), but types differ: edge `reading.quality` is `integer` (`sql-context.toml:81-84`), the layout column is `signed` / `sql_type = "code"` (`layouts/context.toml:113-116`). The readings table is defined in both `default.toml:112` and `context.toml:113`. Hole 42 is half done: it cites `postgres-context.toml`, which no longer exists |
| 5.4 | **Model part to output field map** | `kyubi-sql-sink/central-fields.toml` (`value = ["floating_value","value"]`, `signal = ["point"]`) against `kyubi-payload/central-roles.toml` (`value = ["value"]`, no signal). The first causes hole 55 |
| 5.5 | **Quality mapping onto `QualityClass`** (`kyubi-core/src/reading.rs:80`) | kyubi-clr flag tables (`kyubi-clr/src/flags.rs:1-52`; `connectors/native-{bacnet,dnp3,iec104}/flags.toml`); OPC UA hardcoded (`kyubi-connectors/src/opcua/mapping.rs:273-275`); Sparkplug input's own `QualityRule` (`native-mqtt-in/src/sparkplug_in.rs:47`); MTConnect's own file (`connectors/native-mtconnect/quality.toml`, `native-mtconnect/src/language.rs:32`) |
| 5.6 | **Quality words file `config/quality-words.toml`, four loaders** | `kyubi-presentation/build.rs:6`, `kyubi-mqtt/src/layout.rs:55-57`, `kyubi-collector/src/log_view.rs:378`, `kyubi-role-exports/src/parquet_export.rs:34` |
| 5.7 | **Topic layout `config/publication-layout.toml`, four parsers** | `kyubi-payload/src/topics.rs:59`, `kyubi-payload/src/wire.rs:24`, `kyubi-mqtt/src/layout.rs:29,50`, `kyubi-sink-context/src/publication.rs:44`. The generator rebuilds topics from `kyubi_payload::wire::Wire::shipped()` instead of asking the MQTT output (`kyubi-role-generate/src/output_layout.rs:103-118`). Edge schemas `uns-isa95.toml` and `sparkplug-paths.toml` describe them again |
| 5.8 | **Line protocol** | decode in `kyubi-clr/src/influx_line.rs:16`; encode in `kyubi-sql-sink/src/layout.rs:571`; a copy of the tokenising in `kyubi-sink-process/src/preview.rs:74-85` |
| 5.9 | **Config files embedded by more than one crate** | `config/runtime-defaults.toml`: `kyubi-adapter-contract/build.rs:11`, `kyubi-config/src/lib.rs:10`, `kyubi-tui/src/theme.rs:89`. `config/tui.toml`: `kyubi-config/src/appearance.rs:13`, `kyubi-tui/src/theme.rs:79`. `config/trend.toml`: `kyubi-trend/src/settings.rs:8`, `kyubi-front-door/src/fake_plant.rs:3086`. `config/ask-setup.toml`: `kyubi-role-screen/src/ask_setup.rs:19`, `kyubi-front-door/src/fake_ask.rs:25`. `config/sink-process-defaults.toml`: `kyubi-config/src/installed_sinks.rs:3`, `kyubi-sink-process/src/adapt.rs:199,242`. `config/translation/limits.json`: `kyubi-clr/src/{flags.rs:66,labels.rs:69,layout.rs:259}`, `native-dnp3/src/lib.rs:458`, `native-melsec-mc/src/lib.rs:289` |
| 5.10 | **MQTT timing settings twice** (legacy scalars and a tuning table) | `kyubi-mqtt/src/settings.rs:16` `MqttSettings`, `:76` `LegacyMqttSettings`, reconciled at `:209,243`. A compatibility shim against the dev-phase rule |
| 5.11 | **Pipe frame reader** | shared `kyubi-process/src/framing.rs:1`; the host's own copy `kyubi-source-process/src/lib.rs:1269` (used at `:636`) does not clear the buffer the way the shared one does |
| 5.12 | **HTTP client set-up, seven sites** | `kyubi-http-common/src/client.rs:324`, `kyubi-http-sink/src/lib.rs:29`, `kyubi-ingest-json/src/http_read.rs:194`, `kyubi-ask/src/http.rs:177`, `kyubi-host/src/update/fetch.rs:60`, `kyubi-lease/src/k8s.rs:135`, `native-parquet/src/storage.rs:167` |
| 5.13 | **Two generic HTTP source stacks** | kyubi-ingest-json (native-http-json, native-mtconnect, template-business) against kyubi-http-common (native-graphql, native-grpc, native-websocket, native-http-json-write) |
| 5.14 | **OPC UA client builder** | `kyubi-connectors/src/opcua/session.rs:729`, `kyubi-opcua-write/src/lib.rs:207` |
| 5.15 | **TLS stacks (four)** | rustls with ring (root `Cargo.toml:104` tokio-rustls; kyubi-mqtt:57, kyubi-iec104:27, native-mqtt-in:48, native-grpc:30); rustls with aws-lc-rs (`kyubi-protocol/Cargo.toml:13`, `native-notify/Cargo.toml:30`); native-tls (`native-postgres/Cargo.toml:32-33`, `native-sql-in/Cargo.toml:32-33`); vendored OpenSSL (`kyubi-kafka/Cargo.toml:28`). kyubi-mqtt and native-mqtt-in pull in both rustls providers |
| 5.16 | **SQL drivers set up twice (in and out)** | PostgreSQL: `native-postgres/src/lib.rs:57` and `native-sql-in/src/db.rs:140`, with the TLS connector copied at `:73-75` / `:156-158`. MySQL: `native-mysql/src/lib.rs:52`, `db.rs:247`. SQL Server: `native-sqlserver/src/lib.rs:55`, `db.rs:346` |
| 5.17 | **SQLite stores** | rusqlite in kyubi-config:17, kyubi-collector:43, kyubi-mqtt:30, kyubi-nexo:19, kyubi-ingest-json:27 and kyubi-data-sql (Cargo.toml lines) |
| 5.18 | **Time** | `kyubi-fs/src/calendar.rs:1` claims to be the one home, but `kyubi-payload/src/lib.rs:622` formats ISO 8601 itself. `now_ms()` is redefined in `kyubi-host/src/update.rs:136`, `native-mqtt-in/src/package.rs:550` and `recording.rs:120`. The `time` crate is a direct dependency of fs, sql-sink, native-mtconnect, native-postgres and native-sql-in |
| 5.19 | **Hex** | `kyubi-fs/src/hex.rs`, reimplemented at `kyubi-fs/src/pinned_text.rs:27` and `kyubi-core/src/id.rs:68` |
| 5.20 | **Atomic writes** | `kyubi_fs::{rename,save,replace}` (`kyubi-fs/src/lib.rs:284-333`). Bypassed with a raw `std::fs::rename` and no directory sync in `kyubi-collector/src/state.rs:158`, `kyubi-command-inbox/src/lib.rs:190` and `kyubi-host/src/service/logs.rs:60`. The gateway has its own writer (`kyubi-gateway/src/config.rs:654-670`) |
| 5.21 | **Ontology** | `ontology/ont-001.json` and `context/dictionary/ont-001.toml` (4.9) |
| 5.22 | **Secret store path** | `kyubi-base/src/secrets.rs:14,26` and `kyubi-role-screen/src/ask_setup.rs:115-116` |
| 5.23 | **Accepted near-copies** (guard `COPIED_FILES`, `architecture.rs:2733`) | collector `run_recovery.rs` and connectors `opcua/backfill.rs`; fins `package.rs` and iec104 `package.rs`; native-http-json `main.rs` and template-business `main.rs`; native-influxdb `lib.rs` and native-webhook `lib.rs` |
| 5.24 | **Two write entry points** | the `act` port (`kyubi-engine-api`, routed at `kyubi-front-door/src/server.rs:439-455`) and the `writes` port (`server.rs:899-903`); only `writes` is filled (6.4) |

Not duplicated: Sparkplug topics and codec are shared in kyubi-sparkplug (`topic.rs`, `proto.rs:227`),
used by kyubi-mqtt, native-mqtt-in and kyubi-sparkplug-write. Retry is mostly the shared
`kyubi-retry::Backoff` (`kyubi-retry/src/lib.rs:43`). The host restart `backoff_multiplier`
(`kyubi-adapter-contract/src/fault_control.rs:57`) is a separate notion; whether they overlap is unverified.

---

## 6. Built but not used

- **6.1 Settings validated but never read.**
  - `payload_shape` (4.1).
  - The size, time and cache-trim parts of `tools/build-budget.toml` (4.8).
  - `config/web.toml`: dead config, read by nothing (only `.github/affected.toml:275`).
  - The `pending` metadata key (3.2).
- **6.2 Tools with no caller** (git grep outside docs and tasks):
  - No caller at all: `tools/rules-kat.py`, `tools/rules-rollback.py`, `tools/test-linux.ps1`,
    `tools/native-log.ps1`, `tools/command-demo/`, `tools/platform-check/`.
  - Only their own tests or `.github/affected.toml`: `tools/trim_target.py`, `tools/screens/`,
    `tools/cloud/`, `tools/seed_ontology/` (run by hand).
  - Makefile demos only: `tools/business-demo`, `live-config-demo`, `source-handover-demo`, `batch-demo`.
- **6.3 Record kinds.**
  - `BudgetSummary` is encoded and decoded (`kyubi-rules-contract/src/rules.rs:455,533,608,633`)
    and has a known-answer test (`tests/rules_known_answers.rs:295`). Nothing outside that test
    builds `RulesRecord::BudgetSummary`, so no engine writes it.
  - `GapRecoveryDedupe` and `MappingChangeProvenance` exist only as second names in `NAMES` arrays
    (`kyubi-history-contract/src/gap_recovery.rs:285`, `kyubi-context-contract/src/context_audit.rs:109`).
    Whether anything seals under them: unverified.
- **6.4 Engine API operations with no implementation or no caller.**
  - The edge engine leaves `run`, `act`, `move_data`, `ask`, `link`, `link_admin` and `ask_data`
    as `None` (`kyubi-role-screen/src/front_door.rs:1250-1270`). `data`, `ask_schemas` and
    `ask_field` are filled later (`lib.rs:124,130,146`). Nexo also leaves run, act and move_data
    as `None` (`kyubi-role-central/src/nexo.rs:140-150`).
  - So `/v1/run/*`, `/v1/act/*` and `/v1/move-data/*` (`kyubi-front-door/src/server.rs:439-455,916`)
    answer Unsupported.
  - `RunChange::{Start,Stop,Reload}` (`kyubi-engine-api/src/types.rs:1060-1078`) and
    `MoveChange::{Export,Import,Verify}` (`:1305-1322`) are used only by the fake engine
    (`kyubi-front-door/src/fake.rs:527`) and `tests/contract.rs:56`.
  - LookQuery `Lag`, `Alarms` and `ReadLog` are refused by the edge engine (`front_door.rs:2652-2653`).
  - `evidence_conflicts` (`:2400`) and `register_map` (`:2445`) are implemented, but no web screen calls them.
  - Link `invite` / `revoke` / `enrol` / `import` (`kyubi-engine-api/src/link.rs:25,41,179,189`)
    are handled in kyubi-nexo with no web caller.
  - These were matched by operation name against `web/src` only. A full call-graph check: unverified.
- **6.5 Library crates with no dependants.** None; every library has a production dependant (cargo metadata).
- **6.6 Design claims compared with the code.**
  - `docs/designs/architecture.md:34`, "MQTT/Sparkplug moving onto kyubi-clr": the output side
    has no kyubi-clr dependency.
  - `docs/designs/output-mapping.md` section 2, "shipped and context layouts stop being code paths":
    they are still embedded code paths (`kyubi-sql-sink/src/layout.rs:264-266`).
  - `docs/designs/ontology-map.md:39`, "labels per language (en, pt, de)" built: the label files
    exist (`context/dictionary/languages/`), but which code reads them is unverified (no `include_str!` found).
  - Hole 60, "Kafka encodes through kyubi-sql-sink": not on main; kyubi-kafka has no kyubi-sql-sink
    dependency. It does hold for webhook.
  - Hole 59, "build-budget not wired in": half true; the disk floor is wired (4.8).
  - Hole 56 citation `bundle.rs:206-215` (4.2): those lines check that operator-supplied secret files exist; they write nothing.
  - `docs/designs/site-exclusion.md:3` (lease, witness): consistent with the code.
  - `docs/designs/output-mapping.md` built table (describe only on SQL and MQTT): consistent.

---

## 7. Coupling and layering violations

### 7.1 Reaching into another crate's files

- **Production:**
  - `kyubi-role-screen/src/front_door_relationships.rs:183-184` does
    `include_str!("../../kyubi-sql-sink/layouts/policy.toml")` and `.../layouts/context.toml`,
    with no Cargo edge.
  - The same file copies the SQL output's view-naming rule in `kind_view` (`:186+`).
- **Test only** (`#[path]` / `include_str!`), sharing fixtures without a test-support crate:
  - kyubi-base `lib.rs:490` and `inspect.rs:892,914,1246`
  - kyubi-collector `lib.rs:86,90`; `log_view.rs:2057` reads `native-mqtt-in/tests/fixtures/...`,
    so an engine test reads an adapter's fixture.
  - kyubi-mapping-csv `lib.rs:690`, kyubi-mqtt `lib.rs:55`
  - kyubi-role-rules `runtime/host_tests.rs:15`, kyubi-role-screen `lib.rs:203`

### 7.2 Edges that point the wrong way

| Edge | Evidence | Why it is wrong |
|---|---|---|
| kyubi-collector runs kyubi-ingest-json's HTTP server in its own process; also mapping-csv | `kyubi-collector/src/run.rs:465-476`, `adapter_settings.rs:87`, `channels.rs:68`; `behaviour.rs:816`, `log_view.rs:422,648`, `mapping_commit.rs:147` | an engine library runs an adapter in-process instead of as a package child. kyubi-ingest-json's own description says "no server" while `src/server.rs:91` is `pub async fn serve` |
| kyubi-base → ingest-json, mapping-csv | `kyubi-base/src/inspect.rs`, graph | the same |
| kyubi-role-generate → kyubi-sql-sink | `kyubi-role-generate/src/output_layout.rs:6,58-70` | the generator knows Influx/SQL layout internals and column names |
| native-influxdb, native-webhook, native-notify, native-write-suggest → kyubi-sql-sink | Cargo.toml lines 18, 17, 16, 15 | outputs that are not SQL depend on the SQL output library; allowed by `SINK_DATA` (`architecture.rs:598`) |
| kyubi-sink-process preview renders webhook JSON and Influx lines | `kyubi-sink-process/src/preview.rs:74-85` | the infrastructure host knows output formats |
| kyubi-mqtt (an output) → kyubi-context (the model) | guard exception `architecture.rs:540-556` | an output depends on the context core |
| kyubi-documents → kyubi-names → kyubi-source-process | `kyubi-names/src/lib.rs:13,306-313,337` | a document library pulls in a package server SDK |
| kyubi-register-map → kyubi-rules-lang, kyubi-expr | `kyubi-register-map/src/physics.rs:138-158` | context depends on rules |
| kyubi-lease-contract → kyubi-process | cargo metadata | a contract depends on an implementation library |
| kyubi-front-door → kyubi-http-authorization (marked `package = true`) | `crates/kyubi-http-authorization/Cargo.toml` metadata | a generic door depends on a package-marked crate; the guard checks direct edges only |
| kyubi-config carries rusqlite | `kyubi-config/Cargo.toml:17` | infrastructure carries a database engine (hole 59) |
| kyubi-broker marked `package = true, family = "mqtt"` | `kyubi-broker/Cargo.toml:9-11` | the site broker is classed as a protocol package and so skipped by the vendor scan |

No adapter or package depends on an engine or a role (checked against the production graph).
The nearest cases are sealed-link → kyubi-engine-api and native-notify / native-write-suggest →
kyubi-rules-contract, both allowed as ports.

### 7.3 Hardcoded lists of vendors, adapters, providers

- **No adapter id literals in shared production code.** Every hit is inside test modules, as the
  `adapter_agnostic` scan enforces.
- **Vendor and protocol words in shared production code:**
  - Influx in kyubi-sql-sink (`layout.rs`), kyubi-sink-process (`preview.rs`) and kyubi-role-generate (`influx_roles`).
  - A role named for one format, `kyubi-role-exports` Parquet (`lib.rs:4,30`, `parquet_export.rs:30-73`).
  - Simulator data compiled into the front door (`kyubi-front-door/src/fake_packages.toml`,
    `fake_sources.toml`; not scanned because they are `.toml`).
- **Closed lists in the composition root:** roles (`kyubi-bin/src/main.rs:27-44`) and record-kind
  owners (`main.rs:58-72`).
- **Closed list of Ask providers** (`kyubi-role-screen/src/ask_setup.rs:15-17`).
- **Closed enums that should be pack data:**
  - `PayloadEncoding` and the three other format enums (5.1)
  - `ConceptGroup` (hole 3) and `RelationshipKind` (hole 5)
  - `kyubi-documents/src/lib.rs:39` `Kind` (Dexpi, Drawing, Datasheet, Logbook, Pid, Registers, Scada, ...)
  - `kyubi-context/src/mapping_schema.rs:82` `Group`

### 7.4 God crates

- kyubi-role-screen: 32 dependencies, 29,881 lines.
- kyubi-collector: 24 dependencies, 34 modules, 23,083 lines.
- kyubi-base: 24 dependencies, 16,793 lines.

The collector holds the log, the outputs host (Kokonoe), business ingress, names, ontology
loading, output contracts, the definitions log and site settings. The guard bounds their protocol
edges but not their size or fan-out.

---

## 8. Top 15 architectural risks (most severe first, order after review)

| # | Risk | Evidence | Hole |
|---|---|---|---|
| 1 | Write approvals are not authenticated: an approval is an unsigned `InboxCommand{actor, action, body}` file; the gateway accepts `approve` when the self-declared `actor` string is in `config.approvers`; native-write-suggest, a sink package, writes into the same folder. Any process that can write the folder, a compromised sink included, can forge a person's approval and cause a PLC write. Only folder permissions and the policy digest protect it | `kyubi-adapter-contract/src/adapter_write.rs:287-294`, `kyubi-gateway/src/runtime.rs:479,496`, `native-write-suggest/src/lib.rs:1-6` | 63 (NEW) |
| 2 | Secrets and their keys sit in one folder: `store.key` beside the ciphertext, and `keyring.json` plus the master key beside the encrypted log, so one folder copy opens both; a missing key is silently replaced; secrets reach processes four ways (broker, mqtt-in, iec104, sql-sink read the environment; the gateway resolves from the environment only; `HostSecrets` not zeroized) | 4.2; `kyubi-collector/src/at_rest.rs:54-60`, `kyubi-security/src/secret_store.rs:14,82-83` | 56 |
| 3 | The business preview starts a package without clearing the environment, so it inherits every parent secret and skips the Admission cap | `kyubi-base/src/business_preview.rs:246-247` | 64 (NEW) |
| 4 | Host-wide stops and data loss: one output that cannot be built stops the whole host, reading included; a full disk crashed the host and lost readings on the plant | `kyubi-collector/src/run.rs:144`; section 2 step 3 | 41, 57 |
| 5 | Values dropped under a signed map: non-SQL outputs encode over the SQL crate's layout and drop integer, boolean and text values; the transport dictates the format | 4.1, 4.5, 5.1, 5.4; `kyubi-sql-sink/central-fields.toml:7` | 55, 60 (also 58) |
| 6 | Signed output contracts are plain JSON files overwritten in place, outside the definitions log: no sealed history of who signed which map, no rollback | `kyubi-role-screen/src/front_door_output_fit.rs:602-631`, `kyubi-collector/src/output_contracts.rs:11-20` | 65 (NEW) |
| 7 | Package executables (and the lease witness) are checked, then started later from their path | `kyubi-process/src/lib.rs:172-198`, `kyubi-lease/src/package.rs:99-121` | 38 |
| 8 | Standby and multi-site: take-over is manual only; no written rule for which wins when a site and Nexo change a cross-site rule apart | 1.5; `kyubi-role-rules/src/lib.rs:42-49` | 33 |
| 9 | The collector runs the business HTTP adapter inside its own process, so an adapter fault or exploit lands in the engine; collector, base and screen role are god crates | 7.2, 7.4; `kyubi-collector/src/run.rs:465-476` | 66 (NEW) |
| 10 | Four outputs (Kafka, InfluxDB, Parquet, webhook) have no `describe`, so they are held under a signed contract | 4.4 | 49 (also 47) |
| 11 | Topic layout is parsed in four places and the generator rebuilds topics itself, so generated screens can drift from what the MQTT output sends | 5.7; `kyubi-role-generate/src/output_layout.rs:103-118` | 37 (and 30) |
| 12 | Only three engines are on the bus; learning, decisions and the evidence hub are called directly from the screen role | 4.10, 3.2 | 1 |
| 13 | The guard has blind spots (`include_str!` into another crate, transitive edges, crates the GENERIC rule does not name, opt-in engine metadata, hardcoded lists) and protects only when CI runs | 3.2, 7.1 | 67 (NEW, with 27) |
| 14 | Build footprint: four TLS stacks, six SQLite users, rusqlite in config; only the disk floor of the budget is wired | 4.8, 5.15, 5.17 | 59 |
| 15 | Quality is mapped four ways (flag tables, OPC UA code, Sparkplug rule, MTConnect file) and the quality words file has four loaders | 5.5, 5.6 | 68 (NEW) |

Dropped from the top 15 after review: the table defined twice (hole 42, being fixed) and the OPC UA
point. On OPC UA, `verify_server_certs(secured.is_some())` (`kyubi-opcua-write/src/lib.rs:219`) is
expected (an unsecured session has no certificate to check); the real question is whether writes
may run over an unsecured session at all (hole 31). The dead `act` / `run` / `move-data` routes
beside the real `writes` route (6.4) remain.

Also seen, below the top 15:
- `config/web.toml` is dead config: its session lifetime and timeouts have no effect (hole 69).
- The dictionary loader panics on a missing folder (`kyubi-collector/src/ontology.rs:87`; NEW, near 57).
- The MQTT legacy settings shim (5.10).
- The source host's own frame reader does not clear secret-bearing buffers (5.11).
- Raw renames without a directory sync (5.20).
- Closed enums for concept groups and link kinds (holes 3, 5).

## Unverified

- How FUXA gets live values (beyond the MQTT output).
- How kyubi-screen-reads reaches the gateway's write log.
- Whether webhook's `HttpDatabase` path describes its target.
- Whether `GapRecoveryDedupe` and `MappingChangeProvenance` are ever sealed.
- Which code reads the `languages/*.toml` label files.
- Whether `ont-001-draft.toml` is layered in.
- Whether every guard is green at 0a2e8af2a (nothing was run).
- The link-approval file rewrite (hole 10), not re-read.
- Whether the mini runner calls the build-budget check.
- Engine API caller matching was by name only.
