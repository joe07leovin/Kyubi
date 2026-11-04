# Operations TUI: traffic, health and sealed history

Status foundation and Operate implemented, 2026-11-03. WAL Inspect is implemented in the unified terminal. See [Operate decisions](adr/0026-operate-tui.md). [CLI usage](operations-status.md), [contract](adr/0025-operations-snapshots.md).
This is the next UI milestone after the runtime interfaces are reliable. The supplied terminal reference informs hierarchy, restrained
colour, sparklines and drill-down. Its example latency, quarantine, identity
inference and auto-promotion are not existing Kyubi capabilities.

## Three workspaces

| Workspace | Purpose | Primary content |
|---|---|---|
| Configure | Engineer reviews collection and meaning | Connection tree, signals, inspector, bulk edits, Excel exchange, and read-only Model and Ontology views. |
| Operate | See whether data is moving | Connector tree, traffic/rate trends, measured latency, WAL append health, publication lag and last runtime activation. |
| Inspect | Follow evidence | Read-only raw/mapping/write WAL timeline, record details, hashes, command history and linked RecordRefs. |

Open the applied plant model with **F5 Model** or the ontology with **F6
Ontology**. The **m** and **o** shortcuts also work from Configure. Select
equipment in Model and press **Enter** to open its class. **Esc** from that
class returns to the same equipment. Use **Page Up** and **Page Down** to scroll
details and **r** to refresh either reference. Model reflects the applied mapping
and excludes pending draft edits.

Operate separates sealed ingress readings, publisher acknowledgement cursor
movement, and sealed WAL writes into independently scaled trends. Egress sums
cursor advances across configured publication faces, so a raw record can
contribute once per face. WAL writes count raw records, including evidence
other than readings. Read request volume is not sampled by the collector.

Operate starts with three regions, using the existing Theme and terminal-native
background. Width follows content and minimum usable sizes, rather than forcing
a golden ratio into a narrow terminal. At 80 columns, use one primary pane with
an inspector overlay; wider terminals can show tree, activity and inspector.
Use one accent, stable status colours, dim secondary text, consistent gutters
and clear focused borders. Optional Nerd Font glyphs enhance labels but never
carry meaning alone; Unicode and ASCII fallbacks remain complete. NO_COLOR
keeps focus, text labels and emphasis. No images or fonts are required over SSH.

```text
Kyubi  Configure | Operate | Inspect             workspace / last update
┌ Connectors ─────────┐ ┌ Activity ────────────────────┐ ┌ Inspector ────────┐
│ site               │ │ connector  health  values/s │ │ Source           │
│ └ area             │ │ plc-1      up      ▂▃▅▆▅   │ │ address / type   │
│   ├ plc-1          │ │ cmms-1     idle    ──────   │ │ last event       │
│   └ cmms-1         │ │                            │ │                  │
│                    │ │ WAL     append latency     │ │ Delivery         │
│                    │ │ Kyubi Host    acknowledged lag   │ │ raw head / pos   │
│                    │ │ runtime active / requested │ │                  │
│                    │ │                            │ │ Evidence         │
│                    │ │ selected trend / time range│ │ linked RecordRef │
└────────────────────┘ └────────────────────────────┘ └──────────────────┘
focus / help / inspect                         stale or partial-data notice
```

The diagram contains labels, not invented metric values. Idle static signals
must not look disconnected simply because their values did not change.

## Metrics must say what they measure

| Display | Authoritative source / meaning | Missing or limited evidence |
|---|---|---|
| Connection health | Connector transport/session events, with observation timestamp | Last reading alone cannot establish current session health. |
| Traffic | Received and durably sealed values/second; payload bytes/second separately | WAL file growth is storage growth, not wire bandwidth. |
| WAL latency | Measured append + sync duration; bounded recent window and worst so far | Do not call this network latency or show fabricated p95 from a maximum. |
| MQTT latency | Publish-to-PUBACK elapsed time per face/broker | Only acknowledged samples; absent/down is unavailable, not 0 ms. |
| Publication backlog | Raw durable head minus each face's acknowledged position | Records and elapsed time are different units; report them separately. |
| Value age | Time since local receive; source time displayed separately | Device clock skew is not transport latency. Backfill is explicitly marked. |
| WAL capacity | Actual directory bytes and volume free space, sampled off ingest | Capacity is not an audited event stream or a retention promise. |
| Active configuration | Sealed runtime activation record and linked import | Stored mapping/current pointer is desired state, not proof of activation. |
| Command progress | Sealed request/review/attempt/result/read-back chain | Accepted is AwaitingReadback; Uncertain retains ownership. |

Backend measurements precede charts. A versioned bounded snapshot interface
belongs between the application and TUI; the renderer never opens native
protocol sessions or runs business logic. Missing, stale, reset and unavailable
samples are explicit. Sparklines use a fixed bounded ring/time window and show
the time range. Refresh counters are not persisted as one WAL record per tick.
A metrics/snapshot failure must not block collection or command audit.

## Read-only WAL browser

Reuse the existing RowReader/LogReplay contracts and WAL decoder. The composition
root provides readers to the TUI; the TUI does not depend on the WAL adapter or
create a second parser/storage engine. The browser is a reader beside the sole
writer, including on Windows. Bound page size and follow buffers; pause follow
when inspecting a record, and show new-row count without moving selection.

The list shows sequence, local time, record kind, source and compact summary.
Filters include device, channel, command ID, time and record kind. The inspector
shows raw payload bytes, declared encoding, quality, original/local times,
sequence/hash/previous hash, log identity and structured fields. Follow linked
references across raw, mapping and write logs without treating missing records
as corruption. An actual chain verification failure is displayed explicitly.
Do not badge the entire chain Verified after checking only the visible page.

Raw bytes stay immutable. A name resolved through today's mapping must be
labelled **current mapping**; do not imply historical readings were originally
classified under that name. Show the original source identity and selected
mapping revision. Runtime configuration records identify selection boundaries;
publication replay/birth can project older readings through a newer map.

The initial operations UI is read-only. Selecting a command is inspection,
not resubmission or approval. The Configure workflow keeps human review in its
existing, explicit place. No automatic ontology edits, heuristic promotions,
PLC writes, remote secrets or command approvals are added by this UI milestone.

## Small implementation gates

1. **Snapshot contract and CLI status (implemented).** Truthful counters/units, measured
   durations, per-face positions, freshness and last activation. Test resets,
   process exit, missing data and slow readers without a running terminal.
2. **Operate view (implemented).** Existing theme, responsive panes, explicit keyboard help,
   bounded trends, no invented zeroes. TestBackend text and cell styles at
   80x24 and 160x50, plus NO_COLOR and ASCII fallback.
3. **Inspect view (implemented).** Paged/follow WAL reader, structured record details and
   cross-log links. Test concurrent writer/readers, corrupt/missing data,
   stable selection and large-log memory bounds. Rehearse on Windows/macOS/Linux.

The status foundation now provides versioned source/session/append/PUBACK and
per-face progress observations through `kyubi status`. Existing tools also provide
60-second status lines, worst append time,
view/gap entry counts, read/verify commands, command receipts, and the latest
runtime decision cache. Operate consumes the measured status contract; WAL Inspect is available; capacity/free-space and richer command dashboards remain
future additions.


In Inspect, press **w** to open **Work Orders**. The view lists sealed openMAINT
corrective maintenance revisions with their WAL sequence, order number, status
and subject. Press **/** and append a space and an order number to the existing
filter to see its revisions. Select a row and press **Enter** for the full
record reference and original evidence. Use **PgDn** to scan additional pages.


**F4 Business** groups observed records by dataset, connector instance and
resource. The list shows the last sealed observation for each external ID.
Use **Tab** to switch focus, **Enter** to open the exact WAL evidence, **w** for
the revision timeline, and **Esc** to return to the catalog. **r** refreshes the
catalog. It is read-only and holds up to 2,000 distinct records, with an explicit
partial-results notice at capacity. Connector health requires separate telemetry.

For a separate Business WAL, put `log_dir = "/path/to/business-wal"` in
`channels.business.toml` alongside `channels.toml`. F4 uses that path and F3 uses
the workspace raw WAL. Relative business paths resolve beside the channel
configuration. Keeping the setting separate preserves the configuration
fingerprint used to validate saved collection drafts.
