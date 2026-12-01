# Operations TUI: traffic, health and sealed history

Status foundation and Operate implemented, 2026-11-03. WAL Inspect is implemented in the unified terminal. See [Operate decisions](adr/0026-operate-tui.md). CLI usage, [contract](adr/0025-operations-snapshots.md).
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

---

## See whether Kyubi is moving data

Start collection in one terminal using your selected workspace:

```sh
kyubi run
```

In another terminal:

```sh
kyubi status
kyubi status --json
```

Without a selected workspace, specify the same configuration/state as `run`:

```sh
kyubi --config "$HOME/kyubi-demo-round2/channels.toml" \
  --state "$HOME/kyubi-demo-round2/state" status
```

Look at sealed values, payload bytes/s, append+sync duration, source session
observations and each publication face's persisted backlog/PUBACK sample.
`unavailable` means no usable measurement; it does not mean zero latency or backlog.
Rates start with the second sample. Payload bytes are not network bandwidth.
Raw backlog counts records, which need not correspond one-to-one to MQTT messages.

The status is cached roughly once per second in `state/operations.json`.
Freshness beyond five seconds is Stale. Future timestamps are ClockSkew. The
last sampled process phase is not a liveness probe; after exit it can remain
Running until the cache becomes stale. Do not use this command as a safety or
readiness gate. Runtime selection is separate from broker acknowledgement.

To inspect actual immutable evidence today:

```sh
kyubi read --last 20
kyubi read --gaps --last 10
kyubi read --mapping-history --last 10
kyubi verify
```

Operate and WAL Inspect are available inside the unified TUI.
No new TUI keys, device writes, command approvals or ontology decisions are added
by this status foundation. [Measurement contract and limits](adr/0025-operations-snapshots.md).

Optional installed-package selective-reload rehearsal uses
`connectors/tests/conformance.py --mixed-reload-only --java <java-executable>
--jar <built-driver-jar> --console-runner <disposable-console-runner>`.
Use the temporary Python environment described by the native package README.
The coordinator creates fresh disposable state. The former operations-specific
native-reader rehearsal is retired; it is not current dashboard qualification.

### Read-only dashboard

With `run` collecting in another terminal:

```sh
kyubi open
# Or use the same explicit config/state flags as status.
```

| Key | Action |
|---|---|
| Up/Down or j/k | Select a source or publication face |
| Tab | Switch source / delivery navigation |
| i or Enter | Show details (overlay on smaller terminals) |
| ? / Esc | Help / close overlay |
| q or Ctrl+C | Close dashboard; collection continues |

The dashboard uses your terminal background and the shared semantic palette.
`NO_COLOR=1 kyubi open` retains selection/emphasis without colour.
Rates cover all sources; the inspector shows the selected source/face. A static
value can have a healthy session. Missing trend samples are gaps, not zeroes.
F3 opens WAL Inspect. `read` and `verify` remain available as CLI tools.

F1 Configure / F2 Operate / F3 Inspect are workspaces in one terminal.
Tab retains its panel-navigation meaning. Changes in Configure survive switching.
The separate operate command has been removed.

### WAL Inspect (F3)

Left/Right chooses Raw, Mapping or Write. PgDn/PgUp pages; j/k selects.
i/Enter opens the original record details; j/k scrolls, Esc closes.
/ edits an AND filter such as `device:plc kind:Raw` or `command:demo-1`.
`after:` and `before:` accept inclusive local epoch milliseconds.
f follows; selecting or inspecting pauses follow. r refreshes.
[ and ] choose a linked RecordRef; l follows it; after closing details,
Backspace returns. Missing linked logs are reported without repair.

Previews show at most 50 records, the first 256 payload bytes, original identities
and declared encoding. They do not apply today's mapping or prove the entire
chain valid. Use `kyubi verify` for that explicit check.

On Mac keyboards, Fn may be needed to send F1/F2/F3. Tab still changes the
active workspace's panel focus; it does not discard edits or switch workspaces.


---

## Terminal appearance and operational evidence

The shared visual contract covers Configure, Operate, Inspect, Business, Model
and Ontology. Colors indicate domains; labelled severity and freshness remain
separate. Ingress is cyan, egress violet, writes amber, reads green and ontology
pink. Only the keyboard-owning panel is outlined. Reviews use compact cards;
long evidence remains scrollable. Ordinary selected rows highlight their full width.

Use `?` in a workspace to open contextual help, then type to search its actions.
Esc closes help and restores the workspace. It does not save or discard a draft.
While entering text in a form/filter, keys remain input rather than opening help.
Short hints use the same action descriptions as searchable help. Unicode/ASCII
and NO_COLOR modes keep labels and focus; Nerd Fonts are not required.

### Appearance settings

In F1 press Shift+P, choose **Kyubi appearance**, edit the declared fields,
press Enter to check, Ctrl+R to review, then `y` to save. Esc from review keeps
editing. **Reopen Kyubi** to activate appearance changes. No collector restart,
collection revision, device permission or certificate trust is implied.

The equivalent file workflow uses the same component owner and review action:

```powershell
kyubi workspace settings export --owner kyubi-appearance --out appearance-candidate.toml
# Edit the exported candidate, retaining its schema and expected revision.
kyubi workspace settings apply appearance-candidate.toml
# Review the changes, then repeat with --confirm and the printed review digest.
```

The workspace's `tui.toml`, beside `channels.toml`, remains the authority. The
candidate file is not a live override. An absent authority uses the bundled
appearance asset; an invalid/unreadable existing file reports an error. Existing
branding and domain colors survive loading legacy files without semantic tokens.
RGB channels range from 0 to 255; semantic colors also accept the declared
terminal color names. Branding must be single-line text without controls.
An empty logo hides it; `logo_min_width` is terminal columns.

Reviews bind the exact candidate, opening file state and declared validation
schema. Cooperating writers use the existing file lease; stale updates are refused.
Unmanaged editors do not honor that lease, so simultaneous direct file replacement
is not guaranteed transactional CAS. Use the candidate workflow for reviewed edits.
A leftover `tui.toml.pending` is retained recovery evidence and is never overwritten.
A reported sync failure after replacement is uncertain: reread before retrying.

```mermaid
flowchart LR
    FILE["Workspace tui.toml authority"] --> OPEN["Validated captured appearance"]
    FORM["F1 component form"] --> REVIEW["Shared candidate validation and exact review"]
    CANDIDATE["CLI settings candidate"] --> REVIEW
    REVIEW -->|"explicit confirmation; lease and baseline recheck"| FILE
    OPEN -->|"terminal reopen"| UI["Shared theme across six workspaces"]
    STATUS["Bounded observed status and separate storage sample time"] --> UI
```

### What Operate measurements mean

The app bar describes the **last sampled** collector phase and sample freshness;
it is not a PID probe or authorization verdict. Static signal values do not imply
a broken source. Missing/stale observations never become healthy zero values.

Disk utilization is used bytes divided by the capacity reported for the configured
raw-WAL filesystem. Caller-available space is shown separately from filesystem free
space. Platform APIs and account quotas can limit capacity reporting; inconsistent
or unsupported measurements are unavailable, not replaced with the system drive.

**WAL share of volume** uses logical durable segment lengths divided by that
volume's reported capacity. It is not allocated physical blocks, a retention quota,
the entire workspace size or payload bytes counted in the current process.
Storage measurements have their own timestamp; a fresh status cache cannot make
an old storage observation fresh. A blocked probe does not block ingestion or input.

Publisher backlog is raw records. Its bar is scaled against the largest observed
publisher backlog, not a capacity percentage. PUBACK duration is correlated
acknowledgement timing, not end-to-end delivery lag. Unmeasured read/command rates
stay unavailable; chart gaps are missing evidence, never fabricated zero traffic.

Implementation and qualification evidence belongs to
PASS-009 and
[ADR 0035](adr/0035-tui-appearance-and-storage-observations.md).
