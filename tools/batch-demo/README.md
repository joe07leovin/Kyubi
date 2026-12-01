> **Broken today:** `rehearse.py` passes a broker port that `prepare.py` refuses
> (`--mqtt-port` is retired), and it reads the retired Kokonoe guide. Not fixed during the freeze.

# Reproducible batch-line workspace demo

This is an illustrative process, not a calibrated physical plant model. Each line
has a feed tank, transfer pump, reactor, discharge valve and batch ID/recipe/phase.
There are 15 discoverable signals per line: 13 known roles, Channel07 (intentionally
unclear) and a spare. Phases repeat Fill -> Heat -> Mix -> Discharge -> Idle.
The feed tank refills from an assumed supply during Idle. Source nodes are read-only.

## Setup

From the repository root, build Kyubi and create a Python environment in your
separate demo folder (Python 3.11+). Install `requirements.txt` into that environment.
The automatic rehearsal also needs local `mosquitto`, `mosquitto_passwd` and
`mosquitto_sub` executables on PATH. It uses Unix pseudo-terminals (Mac/Linux/SSH).
No Docker is required and no existing broker/container is changed.

```sh
cargo build -p kyubi-bin
python3 -m venv "$HOME/kyubi-demo-python"
"$HOME/kyubi-demo-python/bin/pip" install -r tools/batch-demo/requirements.txt
```

## Interactive workflow

Generate a NEW folder. Existing paths are refused rather than reset.

```sh
python3 tools/batch-demo/prepare.py "$HOME/kyubi-batch-demo" --lines 2
"$HOME/kyubi-demo-python/bin/python" tools/batch-demo/simulator.py \
  --signals "$HOME/kyubi-batch-demo/signals.json" --port 50020
```

Wait for READY. In another terminal:

```sh
./target/debug/kyubi \
  --config "$HOME/kyubi-batch-demo/channels.toml" \
  --state "$HOME/kyubi-batch-demo/state" workspace open --by engineer
```

The generated connection has NO initial channel list. Browse it in the TUI: all
30 signals are discovered and initially not collected. Select U200 or equipment
with search/Space/*/g, then use `b` to choose collection independently of mapping.
Review U200 known roles Yes; keep Channel07 Not sure and spare No. Capture a
reviewed equipment with `t`, then propose it on the corresponding U300 equipment.
Proposals stay Not sure until reviewed. Missing/ambiguous/type/unit conflicts do
not silently bind. Save with `s`; `a` previews the WHOLE workspace before apply.
Use `?` for keys and docs/getting-started.md for the full screen workflow.

Excel is optional: save/quit, `workspace export-book --out file.xlsx`, edit the
Tags/Equipment summary and independent Collection sheets, then `workspace
import-book file.xlsx --save` to continue in the TUI or `--yes` to apply. Use the
same --config/--state prefix on every command. Applying requires run restart.

To use your broker, generate with `--mqtt-port PORT`. It must allow the prepared
local demo user `kyubi`; set KYUBI_MQTT_USERNAME=kyubi and KYUBI_MQTT_PASSWORD before `run`. The automatic
rehearsal below creates its own private authenticated broker instead.

## Complete short rehearsal

```sh
"$HOME/kyubi-demo-python/bin/python" tools/batch-demo/rehearse.py
```

Optionally pass `--bin /absolute/path/to/kyubi` or `--out /new/evidence/folder`.
It creates fresh temporary state and private loopback broker/simulator ports, then:

1. Browses the live source through the real TUI and explicitly enables collection.
2. Exports Excel, reviews known U200 roles and retains edits back into the TUI.
3. Captures a reviewed tank pattern and accepts its U300 proposals as Not sure.
4. Re-exports Excel, reviews all 26 known roles, keeps two spares No and two
   Channel07 tags Not sure, and atomically applies collection plus mapping.
5. Starts a subscribed observer before collection, records JSON/Sparkplug for a
   short 12-second interval, keeps simulator/broker up while stopping run, observes
   NDEATH, and verifies the raw hash chain.

It saves terminal capture, workbook stages, command/broker/runtime logs, MQTT
capture and result.json. It terminates only processes it started; existing demo
files, brokers, git state and containers remain untouched. The simulator phase
length is shortened to two seconds in this check; normal interactive phases are
30 seconds. This is a short workflow check, not an ignored soak/chaos test.

## Scale evidence and limits

prepare.py supports 1..1000 lines using the same per-line signal definitions,
with configurable source port. For example --lines 100 generates 1,500 signals.
Core/TUI tests exercise 10,000 catalog rows: full-equipment template matching,
explicit selection, hidden selection counts and fixed-size 80x24/160x50 rendering.
These are catalog/workflow correctness checks, not a 10,000-signal ingest benchmark.
High-rate ingestion, memory/queue tuning, reconnect storms and sustained capacity
still need separate measured tests. No #[ignore] tests are run by this rehearsal.
