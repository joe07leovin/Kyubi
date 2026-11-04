# See whether Selvedge is moving data

Start collection in one terminal using your selected workspace:

```sh
selvedge run
```

In another terminal:

```sh
selvedge status
selvedge status --json
```

Without a selected workspace, specify the same configuration/state as `run`:

```sh
selvedge --config "$HOME/selvedge-demo-round2/channels.toml" \
  --state "$HOME/selvedge-demo-round2/state" status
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
selvedge read --last 20
selvedge read --gaps --last 10
selvedge read --mapping-history --last 10
selvedge verify
```

Operate and WAL Inspect are available inside the unified TUI.
No new TUI keys, device writes, command approvals or ontology decisions are added
by this status foundation. [Measurement contract and limits](adr/0025-operations-snapshots.md).

Optional isolated rehearsal (no Docker or existing services):

```sh
"$HOME/selvedge-demo-python/bin/python" tools/live-config-demo/rehearse.py \
  /tmp/selvedge-operations-check --binary target/debug/selvedge \
  --python "$HOME/selvedge-demo-python/bin/python" --check-operations
```

Choose a fresh output directory; the rehearsal does not reset existing data.

## Read-only dashboard

With `run` collecting in another terminal:

```sh
selvedge open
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
`NO_COLOR=1 selvedge open` retains selection/emphasis without colour.
Rates cover all sources; the inspector shows the selected source/face. A static
value can have a healthy session. Missing trend samples are gaps, not zeroes.
F3 opens WAL Inspect. `read` and `verify` remain available as CLI tools.

F1 Configure / F2 Operate / F3 Inspect are workspaces in one terminal.
Tab retains its panel-navigation meaning. Changes in Configure survive switching.
The separate operate command has been removed.

## WAL Inspect (F3)

Left/Right chooses Raw, Mapping or Write. PgDn/PgUp pages; j/k selects.
i/Enter opens the original record details; j/k scrolls, Esc closes.
/ edits an AND filter such as `device:plc kind:Raw` or `command:demo-1`.
`after:` and `before:` accept inclusive local epoch milliseconds.
f follows; selecting or inspecting pauses follow. r refreshes.
[ and ] choose a linked RecordRef; l follows it; after closing details,
Backspace returns. Missing linked logs are reported without repair.

Previews show at most 50 records, the first 256 payload bytes, original identities
and declared encoding. They do not apply today's mapping or prove the entire
chain valid. Use `selvedge verify` for that explicit check.

On Mac keyboards, Fn may be needed to send F1/F2/F3. Tab still changes the
active workspace's panel focus; it does not discard edits or switch workspaces.
