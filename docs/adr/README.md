# Architecture decisions — current reading guide

Current decision (2026-11-10): [0040 — Rules engine, Ask, signing and the web app](0040-rules-ask-signing-web.md).
One rules engine on sealed evidence (plant by default, cloud for cloud-only rules),
Ask as a proposals-only Python service, Ed25519 signing, and a web app built to the
owner's mockup. Supersedes 0038's web removal; earlier web stories stay history.

Scale direction (2026-11-10): [0041 — Scale, overload and failover](0041-scale-overload-and-failover.md).
No ingress load balancer (sources are assigned to runtimes); read budgets protect PLCs
and never drop data; failures become sealed gaps recovered from history; egress keeps
one log position per destination and order per topic.

Flows direction (2026-11-10): [0042 — Cloud copy, two-way commands and business packages](0042-two-way-commands-and-business-packages.md).
Cloud is the owner's account reading a verified replica; Kokonoe accepts standard Sparkplug/MQTT
commands but only the gateway writes (signed write policy or two signers, expiry, readback);
SAP/eMaint are packages with neutral references and signed cross-references. Replaces 0012's
"NCMD never subscribed".

Privacy direction (2026-11-22, proposed): [0044 — Erasing a person by deleting their key](0044-gdpr-crypto-shredding.md).
Names and people's own text are sealed under a per-person key; erasing deletes the key, so the
chain stays whole and the person is unreadable; retained Part 11 signatures wait for their date.

Earlier decision (2026-11-09): [0038 — Web removal and driver priority](0038-web-removal-and-driver-priority.md)
supersedes ADR0036 presentation direction by explicit owner request. PLC4X and
Kyubi-owned adapters remain the active integration direction.

Accepted credential decision (2026-11-09): [0039 — Explicit credential delivery](0039-installed-source-credential-delivery.md)
and design 014 r4
were explicitly approved by Joe Leovin. Environment references and opt-in source-v4
delivery are implemented with native workflow evidence. Source-v1 remains unchanged;
certificate preparation and full adapter acceptance remain open.

Reviewed 2026-11-08 against private main cfb275a (source baseline). This is the
navigation/reconciliation of the 33 baseline records, plus subsequent explicitly labelled
decisions/proposals; it is not a new acceptance backlog.
See the [architecture on one page](../designs/architecture.md) and the
review story for scope/evidence.

## How to read the records

ADRs preserve decision history, alternatives and chronological implementation
notes. An old `Proposed` header may contain shipped slices; an `Accepted` decision
does not establish full operator, release or hardware qualification. The table
below states the current interpretation and links representative implementation;
source presence is not a claim that tests were rerun in this documentation pass.
Read actual amendments and current [rules](../../rules.md) before implementation.
New material architecture decisions still require their own ADR relationship.

- Current names: **Kyubi** collector/local execution runtime, **Kokonoe** sealed
  data publishing, **Nexo** planned central coordination. Historic Kyubi Host/Kokonoe
  wording does not introduce a separate fourth product. Legacy file/module/config/
  topic/hash identifiers are compatibility contracts, not rename requests.
- `Connector` in original records means the current `Source` after 0011. The
  read collector has no device-write capability; audited writes are isolated in
  the separate gateway (0012/0022), with separate raw/mapping/write chain ownership.
- Portability is a design boundary, not proof of every platform. Follow
  verification and [platform checks](../platform-checks.md).
- Use delivery roadmap accepted order,
  configuration audit and [connection status](../adapter-connection-setup.md)
  for remaining work. Older milestone order/next-step paragraphs are historical.

## All-record review

| ADR | Current interpretation and limits | Representative source evidence |
|---|---|---|
| [0001 — Hexagonal architecture](0001-hexagonal-architecture.md) | Core remains runtime/I/O-neutral. Read with 0011, 0021, 0022, 0031 and 0033: two composition roots and explicit leaf/security/config dependencies refine the original rule. | architecture.rs |
| [0002 — Canonical encoding](0002-canonical-hash-encoding.md) | Applied record vocabulary extends through BusinessExecution (15). Two historical headings say Amendment 9; distinguish mapping approval (2026-11-02) from command audit (2026-11-03). Do not renumber records or rewrite frozen identifiers. | [record.rs](../../crates/kyubi-core/src/record.rs) |
| [0003 — WAL storage](0003-wal-storage-format.md) | Engine implemented; Windows amendment 0021 and RecoveryBudget amendment refine the original Unix/recovery text. Defaults are current owned settings, not permission to hardcode historical numbers. Compression/automatic retention remain future work. | [recovery.rs](../../crates/kyubi-wal/src/recovery.rs) |
| [0004 — Sealing and import](0004-edge-seals-cloud-stores.md) | Sealing/import engine and fork rejection exist. Outbound fleet transport, Nexo registration/authentication, residency and recovery are planned. Original two-log/no-listener topology is refined by mapping/write log kinds and local business ingress. | [import.rs](../../crates/kyubi-core/src/import.rs) |
| [0005 — External ingress proposal](0005-front-door-and-python-sidecar.md) | Historical generic telemetry sidecar wire proposal is not the shipped business wire contract. Implemented loopback business ingress is defined by 0029 and its strict submission/receipt contract; do not assume the proposed dedupe window or Modbus/MQTT Sources exist. | [lib.rs](../../crates/kyubi-ingest-json/src/lib.rs) |
| [0006 — MQTT publishing](0006-uns-publisher.md) | Kokonoe is the current product name. MQTT JSON and Sparkplug B exist; 0018 refines early payload/topic/broker proposals. Named downstream applications and live/validated cloud branches are historical/planned context, not runtime dependencies. | [publisher.rs](../../crates/kyubi-mqtt/src/publisher.rs) |
| [0007 — Events and shutdown](0007-connector-events-and-shutdown.md) | Implemented as Source/SourceEvent (0011), with drain/gap semantics. 0013/0016 refine shutdown and terminal failures; current business receipt admission is a separate port, not an implemented generic telemetry sidecar ack variant. | [ports.rs](../../crates/kyubi-core/src/ports.rs) |
| [0008 — Native OPC UA](0008-opc-ua-connector.md) | Native Source implemented with pinned SDK, read-only session, history and reviewed declaration settings. Shared certificate mechanism is 0031; concrete SDK/trust rules remain adapter-owned. Security advisory discussion is historical assessment, not a fresh vulnerability clearance. | [source.rs](../../crates/kyubi-connectors/src/opcua/source.rs) |
| [0009 — Mapping and standards](0009-isa95-isa88-mapping.md) | CSV/XLSX, mapping provenance, optional standard layers and shared review implemented; 0017/0019/0020 refine ontology and connection workspace. Original API/design-page promises are not shipped HTTP/web features. Arbitrary company-schema import/mapping remains roadmap work. | mapping_workspace.rs |
| [0010 — Parquet export](0010-parquet-export.md) | Single acknowledged sealed-segment CLI export implemented. Later column/mapping/partition/automation proposal is not the exact shipped schema. Export does not authorize WAL deletion or prove cloud sync. | parquet_export.rs |
| [0011 — Sources and Sinks](0011-sources-and-sinks.md) | Terms implemented. Package matrix includes future protocols; today 37 installed packages ship (connectors/*/card.toml). Separate gateway write adapters (0022) do not turn read Sources or Kokonoe into write paths. 0031/0033 refine infrastructure dependencies. | [ports.rs](../../crates/kyubi-core/src/ports.rs) |
| [0012 — Separate write gateway](0012-write-back-gateway.md) | Explicit loopback simulator profile implemented, with separate approval and normal-source confirmation. Historical remote kill/production identity proposals are not supported by that profile; 0022 and executable guide define limits. | [main.rs](../../crates/kyubi-gateway/src/main.rs) |
| [0013 — OPC UA hardening](0013-m2b-hardening.md) | As-built fault/soak history exists with bounded-stop refinement. Past runs do not qualify current HEAD or every platform/hardware combination; scoped regression and release evidence remain separate. | [sawtooth.rs](../../crates/kyubi-core/src/testing/sawtooth.rs) |
| [0014 — Log-first publishing](0014-kokonoe.md) | Kokonoe is current name; WAL replay and MQTT projections exist under 0018. General consumer-offset service, collector HA and cloud retention/replication are not implemented by this proposal. | [kokonoe_projection.rs](../../crates/kyubi-mqtt/src/kokonoe_projection.rs) |
| [0015 — History backfill](0015-backfill.md) | Native historical recovery, gap linkage and bounded pending-key confirmation implemented; later admission amendment refines original eviction assumptions. Source history capability and secure-history/hardware qualification are not universal. | [run_backfill.rs](../../crates/kyubi-collector/src/run_backfill.rs) |
| [0016 — Degraded run](0016-terminal-source-failures.md) | Terminal configuration failures are isolated per source and surfaced after drain; source supervision/epochs are extended by 0024. No claim that every future adapter already satisfies the contract. | [run_sources.rs](../../crates/kyubi-collector/src/run_sources.rs) |
| [0017 — Ontology inheritance](0017-ontology-inheritance.md) | Pure inheritance/effective rules and checking exist; planned evidence weights, learned classification and complete workflow should not be inferred from the Proposed record. Model bindings and ontology rules remain distinct. | [mapping_ontology.rs](../../crates/kyubi-context/src/mapping_ontology.rs) |
| [0018 — Publishing details](0018-kokonoe-m6-design.md) | JSON/Sparkplug projections, persisted contiguous positions and broker handling implemented. Kokonoe retains kokonoe identifiers for compatibility. Reserved command topics are not a write capability; gateway uses separate transport/policy. | runner.rs |
| [0019 — Mapping review TUI](0019-mapping-tui.md) | Legacy CSV review retained; connection-first workspace is 0020 and unified shell is 0027. Historical screen/key plans and workspace open are read with current kyubi open shortcuts. | [workspace.rs](../../crates/kyubi-tui/src/workspace.rs) |
| [0020 — Connection workspace](0020-connection-workspace.md) | Combined collection/mapping revision and native connection editing implemented. Discovery, collection, meaning and runtime activation are distinct. Generic installed-package wizard is unfinished; current rules replace historical stop-for-review-after-each-step wording. | workspace.rs |
| [0021 — Windows storage](0021-native-windows-storage.md) | Native implementation exists; filesystem and namespace publication limits remain explicit. CI definitions are not proof of current successful runs or physical power-loss durability; Pi/macOS/full release gates remain separate. | [lib.rs](../../crates/kyubi-fs/src/lib.rs) |
| [0022 — Command application](0022-command-adapter-boundaries.md) | Shared coordinator and separate gateway/transport/native write adapters implemented for the simulator profile. Resource ownership, uncertain reconciliation and no blind retry remain mandatory; production distributed fencing is absent. | [coordinator.rs](../../crates/kyubi-command/src/coordinator.rs) |
| [0023 — Runtime activation](0023-runtime-mapping-activation.md) | Stored desired revision differs from active runtime. Mapping-only original scope is extended by 0024 source handover; not all settings hot-activate. Settings policies in 0033 require restart. | [run_reload.rs](../../crates/kyubi-collector/src/run_reload.rs) |
| [0024 — Source handover](0024-source-handover.md) | Bounded supervision, readiness, epochs and restoration implemented. Current policy capture is extended by 0033. Cross-process rollout, secret-content watching and hardware qualification remain outside this implementation. | [run_sources.rs](../../crates/kyubi-collector/src/run_sources.rs) |
| [0025 — Operations snapshots](0025-operations-snapshots.md) | Measured read-only cache/status contract implemented. Next-UI notes are historical: Operate/Inspect now exist under 0026–0028. Freshness is evidence age, not authorization, readiness or process liveness. | operations.rs |
| [0026 — Operate TUI](0026-operate-tui.md) | Implemented inside kyubi open, F2; standalone kyubi operate was removed by 0027. Historical chart limits are refined by owned presentation policy (0033); sample freshness is not a compliance or health certificate. | [operate.rs](../../crates/kyubi-tui/src/operate.rs) |
| [0027 — Unified terminal](0027-unified-terminal.md) | Current shell has F1 Configure, F2 Operate, F3 Inspect, F4 Business, F5 Model and F6 Ontology. 0028/0030 extend the original three-tab record; controls do not imply completed business mutations. | [shell.rs](../../crates/kyubi-tui/src/shell.rs) |
| [0028 — Evidence browser](0028-read-only-evidence-browser.md) | Paged original evidence and session-local business-ID index implemented. Index is not persistent database search or a complete B+ tree WAL query engine. Detached reads do not repair data or establish whole-chain qualification. | inspect.rs |
| [0029 — Business platform](0029-business-connector-platform.md) | Rust owns target shared host; Python remains current preview/traversal runner. Native GET, process decoding, generic snapshots and page delivery/storage exist as supporting slices (0032); scheduled instances/shared business wizard and qualified vendor workflows remain unfinished. | [business_preview.rs](../../crates/kyubi-base/src/business_preview.rs) |
| [0030 — Business workspace/actions](0030-business-workspace-and-actions.md) | F4 catalog plus typed request/review/execution/readback coordinator foundation implemented. Earlier pending statements are chronological; Business TUI action input, authenticated vendor dispatch and disposable-order end-to-end confirmation remain unfinished. Nexo is deferred. | [business_coordinator.rs](../../crates/kyubi-command/src/business_coordinator.rs) |
| [0031 — Shared certificate preparation](0031-shared-certificate-preparation.md) | Shared security mechanism used by OPC UA profile and HTTPS CA-root profile. Protocol trust rules stay separate; generic HTTPS TUI setup is not implied. No automatic trust or encryption-at-rest qualification. | [lib.rs](../../crates/kyubi-security/src/lib.rs) |
| [0032 — Native business recovery](0032-native-business-outbox.md) | Compatible native SQLite outbox, ownership and retained-page authenticated delivery implemented. Delivery contract in [business-ingest-contract.md](../business-ingest-contract.md); no automatic active-runner switch, scheduled host or generic wizard. | [outbox.rs](../../crates/kyubi-ingest-json/src/outbox.rs) |
| [0033 — Revisioned settings](0033-local-runtime-policy.md) | Embedded revision authority and reviewed TOML file/F1 CAS implemented, current policy document v6 with frozen historical decoding. Component/adapter declarations retain their owners. This is not closure of full configuration inventory/file-TUI-consumer acceptance. | [lib.rs](../../crates/kyubi-config/src/lib.rs) |

| [0034 — Audit reader and SDK boundaries](0034-audit-reader-and-sdk-boundaries.md) | Accepted by explicit user approval of story 007 r2. Configuration receives audit data from composition; concrete reader is in WAL. Exact optional SDK dependency declarations and isolated address-only guards retain command/core separation. | dependency guards |
| [0036 — Web as the primary Kyubi operator interface](0036-web-primary-operator-interface.md) | See the ADR. |
| [0037 — Installed adapters and explicit context models for onboarding](0037-installed-adapters-and-context-models.md) | See the ADR. |
| [0043 — One front door, separate engine capabilities](0043-engine-front-door.md) | See the ADR. |

## Architecture caveats found in this review

[ADR 0035 — Appearance authority and measured storage](0035-tui-appearance-and-storage-observations.md)
was approved with PASS-009 design r2. It retains file-owned appearance, adds the
shared F1/file update path and proposes additive optional storage observations.
Scoped implementation evidence is in PASS-009; this is not a full platform qualification claim.

The architecture dependency test
contains explicit allowlists for filesystem, security, configuration, command and
OPC UA type utilities. It does not prove all application logic has already moved
out of composition: workspace orchestration, operations I/O and source supervision
still have substantial implementation in kyubi-bin. Follow current ownership rules
for future passes; this audit does not refactor or certify SOLID across the codebase.

The engine's HTTP API is `kyubi-engine-api`, served by the front door
(`kyubi-role-screen`, ADR 0043). There is no checks crate and no fast/slow validation
engine. Canonical check
record types and ports alone do not implement that service or workflow.

Business records use the raw WAL; outbox SQLite is recovery state. Settings SQLite
is a separate desired-revision authority, not the evidence journal. The current
business browser's index is session-local; persistent business search remains
planned. WAL retention/compression, cloud replication, multi-user Nexo and
regulated deployment validation remain separate delivery/verification work.

Keep this guide and applicable record notes current when a story changes their
meaning. Do not rewrite immutable formats, fabricate qualification, promote all
historical proposals to Accepted, or erase contradictory historical evidence.

## Settings and evidence relationship

```mermaid
flowchart LR
    CORE["0001 / 0011: neutral ports and adapter ownership"] --> SETTINGS["0033: revisioned settings and captured budgets"]
    CORE --> EVIDENCE["0002 / 0003: immutable WAL formats and integrity"]
    SETTINGS --> INSPECT["0028: bounded read-only evidence browser"]
    EVIDENCE --> INSPECT
    CORE --> COMMAND["0012 / 0022: separate audited write gateway"]
    EVIDENCE --> COMMAND
```

These links describe decision responsibilities, not a claim that every proposed
feature in each record is implemented. Inspection settings adjust presentation
and read budgets without rewriting original WAL evidence or granting writes.
