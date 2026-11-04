# Kyubi (v1)

Kyubi Host is the MQTT publishing layer. The `kyubi` executable uses
`KYUBI_*` environment variables. Existing workspaces can be selected again
with `kyubi workspace use`; the WAL encoding stays compatible. Host reads
the existing `[weft]` configuration and publishes to the same data topics.

Windows: [native PowerShell setup and validation status](docs/windows.md).

**Connect · Store first · Check · Serve**

New here? Follow the [step-by-step setup and demo guide](docs/getting-started.md).

Next: [audited two-way communication, live configuration and CMMS milestones](docs/integration-roadmap.md).

Kyubi reads data from plant machines, writes every reading to a tamper-evident
log before doing anything else, runs simple checks, and serves the results to KairOS
through a read-only API.



---

## 1. Rules that never change

| Rule | Meaning |
|---|---|
| **Store first** | Every reading is written to the log and synced to disk (`fdatasync`) before any check runs |
| **Append only** | Log records are never edited or deleted. A correction is a new record |
| **Read only** | Kyubi never writes to a PLC or any plant system |
| **Silence is explicit** | Missing data becomes a `DataGap` record. Nothing goes quietly missing |

---

## 2. What we build

```
Systems          Sources        Log (WAL)          Checks     Mapping            Outputs (API, Sinks)
OPC UA        →  read only   →  append-only     →  range   →  ISA-95 / ISA-88 →  API (up to ACKED)   → KairOS
Modbus           (one per       hash-chained       stuck      context, outside   Kyubi Host (MQTT)
MQTT/Sparkplug    system)       synced to disk     silence    the sealed         edge-to-cloud forwarding
Python sidecars                 gaps and alarms               reading            Parquet export (history,
 (front door)                         │                                           from sealed segments)
                                      └── sealed segments ────────────────────→  Parquet files
```

Data comes in through **Sources** and goes out through **Sinks** (Kyubi Host, Kyubi's plant namespace (a unified namespace with history and
proof); forwarding; Parquet), one package per system (ADR 0011). OPC UA and Modbus
are Source-only, forever. Live outputs (API, Kyubi Host) read the log directly. Parquet export is for history
(ML, analytics, historian backfill, cloud) and is built from sealed segments.

| Part | Job | Status |
|---|---|---|
| **Systems** | OPC UA servers; Modbus devices; MQTT/Sparkplug brokers; Python sidecars through the front door (ADR 0005) | OPC UA built (M2); front door M5; Modbus, MQTT/Sparkplug later |
| **Sources** | Read only: subscribe or poll, turn protocol messages into `RawReading`s and gaps, never write | OPC UA built (M2) |
| **Log (WAL)** | Store every reading first, in order, hash-chained, synced, replayable after a crash; outages recorded as gaps, faults raised as alarms | Log built (M1); gaps built (M2); alarm wiring M4 |
| **Checks** | Flag readings that are out of range, stuck, or missing, as new records | Planned (later) |
| **Mapping** | Give each channel its ISA-95 path, unit and limits, and ISA-88 batch context; kept as context beside the log, never inside a sealed reading (ADR 0009) | Planned (M3) |
| **API** | Let KairOS read rows since its last bookmark, up to the acknowledged head (`ACKED`). Read only | Planned (M3) |
| **Kyubi Host** | Publish each reading to MQTT under its ISA-95 topic (ADR 0006, 0018) | Built (M6 steps 1–8: JSON and Sparkplug B faces, config, ACLs); step 9 tests written, run pending |
| **Edge-to-cloud forwarding** | Forward the edge's sealed log into the cloud's import log (ADR 0004) | Planned (M7) |
| **Parquet export** | Write sealed segments as Parquet files named with the mapping, each row traceable to its sealed record, for ML, analytics, historian backfill and the cloud; always rebuildable from the log (ADR 0010) | Planned (M6b) |

---


---

## 4. Core types

```rust
pub struct SourceChannel {
    pub device: String,       // e.g. "plc-salts-01"
    pub protocol: Protocol,   // OpcUa | Modbus | Mqtt
    pub address: String,      // node id, register, or topic
}

pub struct RawReading {
    pub channel: SourceChannel,
    pub payload: Vec<u8>,     // the value exactly as received, re-encoded losslessly (ADR 0002)
    pub t_wall: i64,          // UTC ms, when Kyubi received it
    pub t_mono: u64,          // monotonic ns, for ordering and gaps
    pub t_origin: Option<i64> // device timestamp, advisory only
}

pub struct Envelope {
    pub id: u64,              // sequence, starts at 1
    pub prev_hash: [u8; 32],  // hash of the previous envelope (genesis = zeros)
    pub record: RecordType,
    pub reading: RawReading,
    pub hash: [u8; 32],       // SHA-256 over all fields above
}

pub enum RecordType {
    RawPayload,   // a reading as received
    DataGap,      // silence detected
    CheckResult,  // outcome of a check on an earlier record
    Tombstone,    // a logical correction (never a deletion)
}
```

---

## 5. Sources

One trait, one implementation per system (ADR 0007, 0011):

```rust
#[async_trait]
pub trait Source {
    async fn connect(&mut self) -> Result<(), SourceError>;
    async fn browse(&mut self) -> Result<Vec<SourceChannel>, SourceError>;
    /// Readings and gaps, in order, until `shutdown` completes; then the
    /// source closes its session, hands over what it already received, and ends.
    fn run(&mut self, shutdown: BoxFuture<'static, ()>)
        -> BoxStream<'_, Result<SourceEvent, SourceError>>;
}

pub enum SourceEvent {
    Reading(RawReading),
    Gap(DataGap), // channel, cause (Disconnected | Silence | Overflow | Downtime | EncodeFailure), span
}
```

| Protocol | Crate | Mode | Test against |
|---|---|---|---|
| OPC UA | `async-opcua` | Subscribe | Microsoft `opc-plc` in Docker (Prosys optional, manual) |
| Modbus | `tokio-modbus` | Poll (rate per channel) | `tokio-modbus` test server |
| MQTT / Sparkplug B | `paho-mqtt` + `prost` | Subscribe | Local Mosquitto broker |

Sources do no checking and no naming. They only receive and hand over bytes.

The OPC UA source (built in M2, ADR 0008):

- **Read only**, enforced three ways: one module owns the session and
  exposes no write service; clippy bans the write paths; and a test
  records every request on the wire, with security `None` and with
  SignAndEncrypt, over the whole lifecycle.
- **Every outage is a gap.** A refused or reset connection, a server
  restart, a stalled subscription and packets dropped silently each
  become `DataGap` records from the channel's last reading, repeated every
  `gap_heartbeat_s`, until readings come back.
- **Everything is bounded.** Each connect attempt and each subscription's
  creation by `timeouts.connect_ms` (10 s by default); a session that does
  not answer is replaced; reconnects back off with jitter.
- **Security:** SignAndEncrypt with the strongest policy offered; server
  certificates are never trusted automatically.
- **Sampling.** Kyubi records what the server samples; changes between
  samples are never seen. Critical/counter signals: sampling 0 or ≥2×
  change rate. The default stays the publishing interval (ADR 0008, ADR
  0013 step 2).

---

## 6. The log (WAL)

| Property | How |
|---|---|
| Ordered | Monotonic `id` |
| Tamper-evident | Each envelope includes the previous envelope's hash |
| Durable | A batch is acknowledged only after `fdatasync` succeeds |
| Crash-safe | On restart, replay; a half-written tail is discarded |
| Segmented | Files roll over at a size limit; the chain continues across files |

If the chain does not verify on replay, Kyubi stops and raises an alarm.

---

## 7. Checks

Checks run only on records already in the log. Each result is written back as a new
`CheckResult` record that points at the original.

| Check | Flags when |
|---|---|
| **Range** | A value is outside configured physical or operating limits |
| **Stuck** | A value has not changed for longer than its configured window |
| **Silence** | No reading arrives for longer than expected; writes a `DataGap` |

Limits and windows are configured per channel in `config/channels.toml`.

---

## 8. API

Read only. One endpoint to start:

```
GET /rows?since=<id>&limit=<n>
→ [{ id, channel, value, t_wall, record_type, check_status, hash }]
```

KairOS keeps its own bookmark and asks for rows since it.

The data API never writes: it has no endpoint that creates, changes or
deletes anything, ever.

Configuration that people edit, such as the ISA-95/ISA-88 mapping (ADR
0009), is changed only through a separate admin listener:

- Disabled by default. Enabled only in configuration, on its own port,
  never the data API's.
- Bound to localhost unless another address is configured.
- Every request is authenticated; there is no anonymous access.
- It can never modify sealed data: no record, log or hash is reachable
  from it. It changes configuration only.
- Every change is recorded with who made it, what changed (before and
  after) and when, in an append-only history.

Neither listener writes to a PLC or any plant system.

---

## 9. Project layout

```
kyubi/
├── crates/
│   ├── kyubi-core/        types: SourceChannel, RawReading, Envelope, RecordType
│   ├── kyubi-wal/         append-only hash-chained log, replay
│   ├── kyubi-connectors/  Sources: opcua (modbus, mqtt later)
│   ├── kyubi-checks/      range, stuck, silence
│   ├── kyubi-api/         read-only HTTP API
│   └── kyubi-bin/         wires everything together
├── config/channels.toml
└── docs/KYUBI_FULL.md     full target design (reference only)
```

---

## 10. Milestones

In order (planned 2026-10-30): M2b steps 8 to 11 (12 and 13 in the
background) → M3a mapping (ISA-95/88 file + CSV) → M2c backfill (finish) → M6 Kyubi Host (JSON beside
Sparkplug B) → M3b HTTP API (minimal, read-only) → Mapping workspace (ADR 0019, 7 steps: ADR 0017 steps 1-2, core workspace model, stale-base guard, TUI shell, Choose source, Review changes + save, Excel export key) → Ontology rules (6 steps, ADR 0017) → M6c Kyubi Host HA →
M6b Parquet → M4 wiring → M9 write-back gateway → later: M4b, M5, M7, M8, Kyubi HA, optional
Kafka sink. Kyubi Host is Kyubi's plant namespace (a unified namespace with
history and proof), log-first with an MQTT face (ADR 0014).

| # | Deliverable | Done when |
|---|---|---|
| M0 | Workspace, core types, ports | Types compile; hash and chain tests pass |
| M1 | WAL (WalWriter + WalReader) | Write, sync, replay and chain-break tests pass, including real-process crash tests, on macOS and Linux |
| M2 | OPC UA connector | Readings from an OPC UA simulator (`opc-plc` in Docker, locally and in CI) land in the log, with gaps for every outage (ADR 0008) |
| M2b | Hardening | A dead session is dropped without the `close_ms` delete and detected within 15 s by default; a sawtooth signal read Source → WAL → replay shows each value once, in order, with gaps exactly where values are missing; that holds under chaos (network cut, silent drop, server restart, clock jump either way, fast signal, thousands of tags, bad quality, slow server, client certificate expiry mid-run) and in soak runs of hours, then days, with random chaos; CODESYS soft-PLC is the realistic target (users, certificates, encryption; sawtooth, counter, square, slow trend, read/write points), unlicensed so short chaos runs restart its runtime each session inside its ~2 h demo window, while multi-day soak runs on `opc-plc` until a licence is bought; `opc-plc` stays in CI; OpenPLC is the future Modbus target. Steps: 1 dead-session detection ≤ 15 s; 2 sawtooth integrity checker on `opc-plc` `StepUp`; 3 silent drop, 4+5 mixed (cut, restart, silent drop), 6–11 one chaos case each, chaos nightly in CI; 12 CODESYS; 13 soak (ADR 0013, "Plan") |
| M3a | ISA-95 and ISA-88 mapping | The mapping file per channel (ISA-95 path, unit of measure, min, max, batch context); `mapping export` writes a CSV with parts suggested from the browse tree, and `mapping import` checks every row and names each problem by row and tag (ADR 0009) |
| M2c | Backfill | After a reconnect, values the server still holds for a gap are read with `HistoryRead` (raw, chunked, rate-limited so live data is never starved), deduplicated, and sealed as late records (source: backfill); the original gap stays, and a link record names it with the count recovered and `Full`, `Partial` or `NotRecoverable` (tags without history); `HistoryUpdate` never on the wire; tested on a server with history and on `opc-plc` without (ADR 0015) |
| TUI | Mapping workspace | `kyubi mapping review <draft>`: a terminal mapping workspace (ratatui, 80x24, keyboard only, SSH safe) with tabs (Equipment, Sources, Review changes) over a captured export; equipment with fields, source tags and class-level requirements (ADR 0017 steps 1 and 2); Choose source and Confirm connection flows; edit operations pure core with an undo log in `ReviewSession`; save through `MappingApply` with a stale-base guard; Excel export key; no new write path, no PLC access. First slice: create TK201, bind Level, check, save, reopen, export to Excel (ADR 0019) |
| Ont | Ontology rules | Each ONT-001 machine type carries rules (`must_have`, `can_have`, `cannot_have` measures, `parts`) that children inherit by adding, never contradicting (checked on load); the mapping check warns on a missing must-have or a present cannot-have; `ontology show` prints Kind·Must·Can·Can't·Parts and the export flags missing must-haves; the workbook gets a Check column, a Rule answer column (Fix later / Correct as is / Wrong machine type) and a Note; "Correct as is" is stored as a rule exception and `kyubi ontology rule-proposals` lists proposals from exceptions with plain counts; step 6 Evidence & weights: seed rules carry a prior (pseudo-counts per edge), every human decision is evidence (confirm strengthens, correct moves weight, "Correct as is" weakens the rule, "No" is neutral), new kinds start from the parent scaled down, weights are recomputed from seed priors + mapping history (per site and combined, site influence capped), used for ranking pre-fill, Confidence, grouping by set overlap and rule proposals; nothing changes ONT-001 automatically; no ML, counts only (ADR 0017) |
| M6 | Kyubi Host | Readings appear in Mosquitto as **Sparkplug B** (KairOS consumes it) and, beside it, as **JSON** (so `mosquitto_sub` and MQTT Explorer show readable values), each with their `RecordRef`, under topics from the M3a mapping, or the raw channel name, marked unmapped, until a channel is mapped; a **multi-broker failover list**; on (re)connecting, the **latest values are republished from the log** as a **compacted view**; a restart resumes from the persisted position with no gaps. Points are folders (`.../signal/state` now; `.../cmd` reserved for M9); the broker is a disposable cache, everything durable is in the log. Steps: 1 `WeftTransport` port + MQTT adapter (`kyubi-mqtt`, rumqttc), connect/failover/TLS; 2 topic tree from the M3a mapping + escaping + rename clears; 3 JSON payload (value, quality, status, sourceTime, recordRef, seq, mappingVersion, kind, source, gap, recovery); 4 log reader + persisted position, resume with no gaps, dedup by `seq`; 5 compacted view, retained birth, will, `_status`; 6 gaps and backfill (gap retained, backfill forward-only, `_recovery`); 7 Sparkplug B beside JSON (birth/death, seq, aliases, metric properties); 8 config + ACLs + which points publish; 9 integration (`mosquitto_sub`, reconnect, restart, mapping change) and soak `#[ignore]` (ADR 0006, 0014, 0018). **Open:** step 9 is written (`crates/kyubi-bin/tests/weft_integration.rs`, `weft_run_soak.rs`, `tools/weft-sparkplug-check/`); M6 is done only when all seven integration tests and the Sparkplug decode script have been run and pass |
| M6c | Kyubi Host HA | Two Mosquitto brokers; tests kill a broker mid-run, and consumers recover through the log face with no loss; optional keepalived for a floating address (ADR 0014) |
| M6b | Parquet export | Each sealed segment becomes a Parquet file (time, ISA-95 name, exact typed value, unit, quality, gap cause and span, batch, phase, record number); every row leads back to its sealed record; deleting the files and rebuilding them from the log gives the same rows (ADR 0010) |
| M4 | Pipeline wiring | Simulator → log → Kyubi Host and Parquet work end to end from config |
| M3b | Read-only HTTP API | Minimal, after M6: rows since a record number, the model (channels with their M3a mapping) and gaps, plus the acknowledged head, served as JSON, with `curl` examples in the docs; **committed consumer offsets** (record numbers kept per consumer, ADR 0014) follow later |
| M9 | Write-back gateway | One allowlisted register on a simulator is written through the separate gateway process, only once approved, and confirmed by reading it back; every step sealed (ADR 0012) |
| Later | Production-ready delivery (M4b) | A signed container image with an SBOM is built in CI; health and metrics endpoints answer; a dependency audit is part of the gate; a GitOps example deploys it; an open62541 evaluation spike (unpatched RSA advisory, ADR 0008) is done before the first regulated site |
| Later | Front door and Python sidecar (M5) | A sidecar's readings land in the log; `POST /ingest` answers with the `RecordRef` only after sync; retries never duplicate (ADR 0005) |
| Later | Edge-to-cloud forwarding (M7) | An edge forwards its raw log over mTLS into the cloud's import log; the heads match; the edge deletes only segments the cloud has acknowledged (ADR 0004) |
| Later | kyubi-bridge, plan only (M8) | A design for a separate CMMS ⇄ ERP bridge binary that reuses core and the WAL as a tamper-evident audit trail |
| Later | Kyubi HA | Two Kyubi instances read the same plant, each sealing its own chain |
| Later | Optional Kafka sink | Kyubi Host forwards sealed records to a site's own Kafka, for sites that run one (ADR 0014) |
| Later | Modbus, MQTT/Sparkplug Sources, checks | Each added behind its port |
| Later | Mapping in KairOS | The KairOS Design page maps tags (per machine, a batch section per unit, a bulk table) through a Kyubi mapping endpoint that records who changed what (ADR 0009) |

---

## 11. Run it

```bash
cargo build
cargo test
cargo install --path crates/kyubi-bin     # installs kyubi
kyubi --help
```

Before every commit:

```bash
cargo fmt && cargo clippy -- -D warnings && cargo test
```


### Opt-in audited simulator commands

The read process and its Sources remain read-only. A separate `kyubi-gateway`
now supports an explicitly consented, loopback-only OPC UA simulator return path:
MQTT request → independent approval → sealed attempt → native Int16 Write →
normal Source/raw WAL read-back → correlated result. It reuses the existing WAL
engine with a separate Write chain. [Setup, rehearsal and limits](docs/command-gateway.md).
Production plant writes, secured writer identities and distributed fencing are
not part of this simulator profile.

Mapping-only revisions can now activate without restarting the collector; the
raw WAL records selection or refusal separately from the stored import.
Collection and connection changes still require restart. See
[activation scope](docs/adr/0023-runtime-mapping-activation.md) and the
[operations TUI / WAL browser plan](docs/operations-tui.md).
