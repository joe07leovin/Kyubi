# Selvedge: setup and first run

A step-by-step guide for macOS. Start with the batch demo. Try the Docker source
afterwards. Run one code block at a time. If a command reports an error, stop and
check the troubleshooting section before continuing.

**First time:** follow steps 1–11. **Already installed:** start at step 3.
**Resume an existing demo:** step 13. **Docker trial:** step 17.
Before a fresh trial, stop any old collector with Ctrl+C, then stop its simulator.
For a clean MQTT Explorer view, also stop your old demo broker with Ctrl+C before
section 5. You may reuse a known broker on 18830, but it can retain earlier topics.
Run only one collector at a time during this walkthrough.

## What you will see

```text
OPC UA source
    │
    ▼
Browse in Selvedge → choose collection → review meaning → apply
    │
    ▼
Read and store values → publish approved signals → MQTT Explorer
```

The TUI configures the workflow. `selvedge run` collects values. Excel is an
optional editor of the same draft; live values never flow through Excel.

## 1. Install the tools once

You need Git, Rust/Cargo, Python 3.11 or newer and Mosquitto. MQTT Explorer is
optional. Docker is only needed for the second demo.

On a Mac with [Homebrew](https://docs.brew.sh/Installation) installed:

```sh
brew install python mosquitto
```

If Rust is missing, use the [official Rust installer](https://rust-lang.org/tools/install/):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

If Git or the macOS build tools are missing, run this and finish the installer:

```sh
xcode-select --install
```

Check the tools:

```sh
git --version
cargo --version
python3 --version
mosquitto -h
```

If Mosquitto is not on PATH, this is the Homebrew location:

```sh
"$(brew --prefix)/sbin/mosquitto" -h
```

Homebrew's [Mosquitto package](https://formulae.brew.sh/formula/mosquitto) supplies
both the broker and `mosquitto_sub`. You do not need to start its background service;
we will start our own broker on port 18830.

## 2. Get the project and install the command

This guide uses `$HOME/Desktop/Rosettalight` as the source folder, matching our
working checkout. Runtime data will live elsewhere.

**If that checkout already exists**, use it:

```sh
cd "$HOME/Desktop/Rosettalight"
git status --short
```

If the status is empty, update it:

```sh
git pull --ff-only
```

If status lists changes, review them first. Do not discard them to follow this guide.

**If you do not have the project**, clone it instead. You need access to the repository:

```sh
mkdir -p "$HOME/Desktop"
git clone https://github.com/gallarus-industry-solutions/gis.selvedge.git "$HOME/Desktop/Rosettalight"
cd "$HOME/Desktop/Rosettalight"
```

Build and install the `selvedge` command in one step:

```sh
cargo install --path crates/selvedge-bin --locked --debug --force
selvedge --help
```

This first build can take time. Cargo uses the toolchain pinned in
`rust-toolchain.toml`. Repeat the install command after pulling code changes to
update the executable on PATH. Installing the executable does not erase demo state.

Prepare a Python environment outside the project:

```sh
python3 -m venv "$HOME/selvedge-demo-python"
"$HOME/selvedge-demo-python/bin/pip" install -r tools/batch-demo/requirements.txt
```

You only need to repeat the dependency install when requirements change.

## 3. Create fresh batch-demo data

Run from the project folder:

```sh
python3 tools/batch-demo/prepare.py "$HOME/selvedge-walkthrough" --lines 2 --mqtt-port 18830
```

Expected: it prints `/Users/your-name/selvedge-walkthrough`.

This creates two simulated batch lines, U200 and U300, with 30 signals in total.
MQTT is configured before the first apply. Nothing is collected yet.

The folder must be new. If it already exists, resume it using section 13, or
choose a different folder name consistently throughout the following steps.
Do not delete an existing demo just to repeat the walkthrough.

## 4. Terminal A: start the OPC UA simulator

Open a terminal tab and leave this command running:

```sh
"$HOME/selvedge-demo-python/bin/python" "$HOME/Desktop/Rosettalight/tools/batch-demo/simulator.py" \
  --signals "$HOME/selvedge-walkthrough/signals.json" --port 50020
```

Expected:

```text
READY: 2 batch lines, 30 signals, OPC UA port 50020
U200: ... Fill | U300: ... Heat
```

The simulator changes values and phases. Selvedge has not started collecting.
This is an illustrative process, rather than a calibrated plant simulation.

## 5. Terminal B: start the MQTT broker

Open another tab. Create the local broker configuration once:

```sh
cat > "$HOME/selvedge-walkthrough/mosquitto.conf" <<'CONF'
listener 18830 127.0.0.1
allow_anonymous true
persistence false
CONF
```

Start it and leave this tab running:

```sh
"$(brew --prefix)/sbin/mosquitto" -c "$HOME/selvedge-walkthrough/mosquitto.conf" -v
```

Expected: `Opening ipv4 listen socket on port 18830` and `running`.

This broker accepts local connections without authentication and keeps no data
after it stops. It is a local demonstration configuration. Selvedge's stored log
is separate and persists in the demo folder.

## 6. Terminal C: select the workspace and browse

Open a third tab. These commands work from any folder:

```sh
selvedge workspace use "$HOME/selvedge-walkthrough"
selvedge workspace current
selvedge open
```

The selected workspace is remembered for subsequent commands and new terminals.
`workspace current` shows exactly which configuration and state folder you selected.

In the TUI:

1. Highlight **batch-plc** in the left tree.
2. Press **Enter** to browse metadata.
3. Wait for **30 signals**.

The left tree groups the draft by connection, site, area, process unit and equipment.
Unreviewed names are suggestions. Browsing does not start collection.

## 7. Enable collection for all 30 signals

1. Press **Tab** to focus Signals, if needed.
2. Press **`*`** to select all visible signals.
3. Check **30 selected, 0 hidden**.
4. Press **`b`**, choose **Enable collection**, then **Enter**.
5. Press **`y`** to confirm.
6. Press **`s`** to save the draft.

Expected: Collect is **On** and answers remain **Not sure**.

Collection and mapping approval are separate. We will collect all 30 signals,
but initially publish only the four tank signals we explicitly review.

## 8. Review the first tank and capture its pattern

1. Press **Tab** to focus the tree.
2. Highlight **TK-201 under U200**, then press **Enter**.
3. Check that only **level** and **temperature** appear.
4. Press **`*`**. Check **2 selected, 0 hidden**.
5. Press **`b`**, choose **Mapping: Yes**, **Enter**, then **`y`**.
6. Press **`s`**.
7. On either tank row, press **`t`**.
8. Choose **Capture reviewed equipment**, name it **tank-v1**, and confirm.

A pattern stores reviewed field definitions. It does not copy the first tank's
source addresses or location to another tank.

## 9. Reuse the pattern on the second tank

1. Press **Tab** to return to the tree.
2. Highlight **TK-301 under U300**, then press **Enter**.
3. On either signal, press **`t`** and choose **tank-v1**.
4. Check the preview proposes TK-301's **level** and **temperature**.
5. Press **`y`** to accept the proposals. They remain **Not sure**.
6. Press **`*`** and check **2 selected, 0 hidden**.
7. Press **`b`**, choose **Mapping: Yes**, **Enter**, then **`y`**.
8. Press **`s`**.

Expected: four signals now have Yes answers across the whole workspace.

## 10. Apply the configuration

1. Press **`a`**.
2. Check the whole-workspace preview shows:

   - **30 selected for collection**
   - **4 Yes**
   - **4 eligible for publication**

3. Press **`y`** to apply.
4. Press **`q`** to exit the TUI.

Apply activates a stored configuration revision. It does not start the collector.
If a collector is already running, stop it and restart after applying changes.

## 11. Connect an observer, then start collection

In [MQTT Explorer](https://github.com/thomasnordquist/MQTT-Explorer), create a connection:

| Setting | Value |
|---|---|
| Host | `127.0.0.1` |
| Port | `18830` |
| TLS | Off |
| Username / password | Blank |

Connect before starting Selvedge so you can observe Sparkplug birth messages.
The Explorer's Publish controls are not needed for this demo.

Alternatively, open a fourth terminal tab for readable JSON messages:

```sh
mosquitto_sub -h 127.0.0.1 -p 18830 -t 'weft/#' -v
```

Back in Terminal C, start Selvedge:

```sh
SELVEDGE_MQTT_PASSWORD=demo selvedge run
```

The generated batch configuration expects that environment variable. `demo` is
just a demonstration value for our local broker, not a Mac or GitHub password.

Expected startup: **30 channels, 4 mapped, 26 unmapped**. Later, the status should
show the device connected and values sealed. Leave this tab running.

In MQTT Explorer, expand:

```text
weft / gis / pbg / mixing-area
  u200 / tk-201 / level / state
  u200 / tk-201 / temperature / state
  u300 / tk-301 / level / state
  u300 / tk-301 / temperature / state
```

Click a `state` topic to read its JSON. `spBv1.0` carries Sparkplug birth and data
messages; their binary payloads may look unreadable in a generic MQTT viewer.
`weft-meta` carries status and recovery information.

**Checkpoint:** the source, stored log and MQTT outputs now work together.

## 12. Inspect the plant model, ontology and stored values

In another terminal, while the collector runs:

```sh
selvedge workspace current
selvedge model show
selvedge ontology show
selvedge read --last 10
```

- **Model:** the actual approved plant structure, initially the two tanks.
- **Ontology:** the vocabulary of equipment classes, measurements and relationships.
- **Read:** readings already stored in the log, with timestamps and quality.

### Optional: publish the batch context too

1. Run `selvedge open` in another terminal.
2. In the tree, open **R-201 under U200**.
3. Highlight **batch-id**, press **`y`**.
4. Highlight **recipe-name**, press **`y`**.
5. Highlight **phase**, press **`y`**.
6. Press **`s`**, then **`a`**. Check **7 Yes, 7 eligible, 30 collected**.
7. Press **`y`**, then **`q`**.
8. Stop the collector with **Ctrl+C**, then restart it:

```sh
SELVEDGE_MQTT_PASSWORD=demo selvedge run
```

MQTT Explorer now shows `u200 / r-201 / batch-id`, `recipe-name` and `phase`.
These are separate signals. Automatic timestamp-based association of every reading
with its batch and phase is outside the current demo.

## 13. Stop cleanly and resume later

First press **Ctrl+C once in Terminal C**, the collector. Wait for **Stopped**.
Then verify the stored log:

```sh
selvedge verify
selvedge read --gaps --last 5
```

Startup after a pause and orderly stopping can record downtime markers per channel.
A gap is an explicit interval without observations, not a count of lost values.
Inspect its cause before interpreting it as a fault.

After Selvedge stops, press **Ctrl+C** in the simulator and broker tabs. You can
also stop the optional subscriber. Keep the demo folder.

**Next session:** repeat the simulator command in section 4 and the broker start
command in section 5. Do not regenerate the folder or overwrite its configuration.
Then, in another terminal:

```sh
selvedge workspace use "$HOME/selvedge-walkthrough"
SELVEDGE_MQTT_PASSWORD=demo selvedge run
```

The mapping, collection choices and log survive. Reopen `selvedge open` whenever
you need to review or change the configuration.

## 14. Edit several fields in one form

Use this when several signals share a location or equipment name:

1. Select the intended branch in the tree and press Enter.
2. Press **`*`** and inspect selected/hidden counts.
3. Press **`b`** and choose **Edit fields together...**.
4. Every field starts as **Keep unchanged**, even when selected values differ.
5. Use **Tab** to move to a field. **Enter** opens its input.
6. Type the value and press **Enter** to stage it. The form stays open.
7. Repeat for other fields. **`c`** explicitly clears a field; **`k`** keeps it.
8. Press **F2**, or focus **Preview changes** and press Enter.
9. Inspect the before/after values and exact target set. **Esc** returns to the form.
10. Press **`y`** once to update the draft. Then **`s`** saves; **`a`** previews activation.

**Individual editing still works:** highlight one row and press **Enter/e**. It
changes only that row, even when others are selected. Clearing a required field
can leave a draft incomplete; activation will require fixing it.

Inspector: **`[` / `]`** switches Meaning, Source and Review. **`i`** expands it;
Left/Right switches expanded tabs and j/k scrolls. **`?`** shows key help.

Optional icons, if your terminal uses a [Nerd Font](https://www.nerdfonts.com/):

```sh
SELVEDGE_NERD_FONT=1 selvedge open
```

Remove the variable if you see missing-character boxes. No special font is
required for the standard Unicode or ASCII tree.

## 15. Optional Excel round trip

Save with `s`, exit the TUI with `q`, then:

```sh
selvedge export "$HOME/selvedge-walkthrough/review.xlsx"
```

Open that file in Excel. **Tags / Use it?** controls mapping approval; the separate
**Collection / Collect?** sheet controls collection. The example row is not a source
tag. Leave source identities and hidden context sheets intact.

Save and close Excel. Preview, then retain the edits for the TUI:

```sh
selvedge import "$HOME/selvedge-walkthrough/review.xlsx"
selvedge import "$HOME/selvedge-walkthrough/review.xlsx" --save
selvedge open
```

Alternatively, `--yes` applies the combined revision instead of retaining it.
A stale workbook is refused; re-export if the draft or stored revision changed.
You do not need Excel to complete either demo.

## 16. Where everything is stored

| Location | Contains |
|---|---|
| `$HOME/Desktop/Rosettalight` | Project source code |
| `$HOME/selvedge-demo-python` | Python environment |
| `$HOME/selvedge-walkthrough/channels.toml` | Source, runtime paths and MQTT settings |
| `$HOME/selvedge-walkthrough/state/raw/` | Recorded values and gap records |
| `$HOME/selvedge-walkthrough/state/workspace-draft.json` | Saved TUI draft |
| `$HOME/selvedge-walkthrough/state/equipment-templates.json` | Captured equipment patterns |
| `$HOME/selvedge-walkthrough/state/mapping.csv.bundles/` | Applied mapping/collection revisions |

The active mapping is inside the bundle named by `mapping.csv.bundles/current`.
There need not be a standalone `state/mapping.csv` file. Use **`selvedge check`**
to check the active stored mapping instead of guessing its path. Its internal file
may show a legacy-export warning; importing an older external file still needs
its own protection/confirmation.

The remembered workspace lives under `$HOME/.config/selvedge`, or XDG_CONFIG_HOME
when set. `selvedge workspace forget` clears that selection and preserves all data.

## 17. Try the Docker OPC UA source

This uses separate state and a different edge name. Stop `selvedge run` before
switching workspaces. Keep the broker on port 18830 running. The Python simulator
can stop; Docker supplies this trial's source.

Docker Desktop must be running. Check for the container we previously used:

```sh
docker ps -a --filter name=selvedge-demo-plc --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}'
```

- If it is **Up** on port 50000, reuse it.
- If it exists but is stopped, run `docker start selvedge-demo-plc`.
- If it does not exist, create it:

```sh
docker run -d --name selvedge-demo-plc -p 127.0.0.1:50000:50000 \
  mcr.microsoft.com/iotedge/opc-plc --pn=50000 --autoaccept --unsecuretransport
```

Create a NEW demo folder, then its configuration. Stop if `mkdir` says it exists;
resume the existing workspace instead of overwriting its configuration.

```sh
mkdir "$HOME/selvedge-docker-walkthrough"
```

```sh
cat > "$HOME/selvedge-docker-walkthrough/channels.toml" <<CONF
[edge]
id = "docker-demo"
enterprise = "gis"
site = "pbg"
standards = ["isa95"]
ontology = "$HOME/Desktop/Rosettalight/ontology/ont-001.json"
state_dir = "$HOME/selvedge-docker-walkthrough/state"
log_dir = "$HOME/selvedge-docker-walkthrough/state/raw"

[[opcua.device]]
id = "opc-plc"
endpoint = "opc.tcp://127.0.0.1:50000"
security = { mode = "none", acknowledge_insecure = true }
identity = { kind = "anonymous" }
publishing_interval_ms = 1000
browse = { root = "nsu=http://microsoft.com/Opc/OpcPlc/;s=Basic", max_depth = 4, max_nodes = 100 }
timeouts = { connect_ms = 10000, session_ms = 30000, close_ms = 1000, session_close_ms = 5000, dead_session_ms = 15000 }

[weft]
enabled = true
publish_unmapped = false
sparkplug_group = "plant"
sparkplug_edge_node = "docker-demo"
shutdown_timeout_ms = 3000

[[weft.broker]]
host = "127.0.0.1"
port = 18830
CONF
```

Then:

```sh
selvedge workspace use "$HOME/selvedge-docker-walkthrough"
selvedge open
```

1. Press Enter on **opc-plc**. Our tested Basic branch exposes **StepUp,
   AlternatingBoolean, RandomSignedInt32 and RandomUnsignedInt32**. If it differs,
   inspect the server before continuing. We deliberately avoid its large ReferenceTest tree.
2. Select all four with `*`. Enable collection through `b`, Enter, `y`.
3. Open **Edit fields together...** and stage:

   | Field | Value |
   |---|---|
   | Area | `simulation` |
   | Process unit | `basic` |
   | Equipment | `opc-simulator` |

4. Keep Site unchanged. Leave Class and Measurement unspecified: these generic
   test signals do not establish a real machine class or physical measurement.
5. F2 previews the fields; `y` confirms them to the draft.
6. With all four still selected, use `b` / Mapping: Yes / Enter / `y`.
7. Save with `s`, preview with `a`. Check **4 collected, 4 Yes, 4 eligible**.
8. Apply with `y`, then exit with `q`.

Start the collector:

```sh
selvedge run
```

No password environment variable is required by this Docker configuration.
MQTT Explorer should show four signals under:

```text
weft / gis / pbg / simulation / basic / opc-simulator
```

Our location/equipment labels describe a logical test group, rather than context
supplied by the server. Stop with Ctrl+C, then `selvedge verify`. The same collection,
review, storage and publication workflow works with both OPC UA sources.

## Troubleshooting

| What you see | What to do |
|---|---|
| `selvedge: command not found` | Run `. "$HOME/.cargo/env"`; check `command -v selvedge`. |
| `./target/debug/selvedge` not found from `~` | Use the installed `selvedge` command. Relative paths depend on your current folder. |
| Existing folder refused | Resume it, or choose a fresh name. Do not overwrite its state. |
| Port already in use | A simulator/broker may already be running. Reuse it, or stop the old process in its own terminal. |
| No signals yet | Select the configured connection and press Enter to browse. |
| Unassigned / Low confidence | Supply real context, or keep Not sure. Do not invent plant equipment. |
| Hidden selections | `*` replaces selection with exactly the visible branch/filter; check the counts. `c` clears selection. |
| Only `$SYS` in MQTT Explorer | Check `selvedge run` is running, the workspace is correct, and there are eligible Yes mappings. |
| MQTT Explorer uses `test.mosquitto.org` | Change Host to `127.0.0.1`, Port to `18830`. |
| Password environment variable missing | For the generated batch demo, use `SELVEDGE_MQTT_PASSWORD=demo selvedge run`. |
| Configuration changed; refresh/apply required | Stop run. Preserve the old draft, reopen a fresh review and reapply. See [configuration recovery](workspace-demo.md#connection-or-publisher-configuration-changes-after-apply). Configure MQTT before first apply. |
| Stored mapping file not found | Use `selvedge check`; mapping files live in revision bundles. |
| Old data still appears in MQTT Explorer | Repeated batch demos reuse topic paths. Inspect timestamps; restart our nonpersistent broker for a clean view. The Docker trial uses the separate simulation branch. |
| Security mode None warning | Expected for these local simulators. The guide intentionally acknowledges their insecure transport. |

## Daily command card

```sh
selvedge workspace current
selvedge open
selvedge check
selvedge model show
selvedge ontology show
selvedge read --last 10
selvedge verify
```

For the generated batch workspace: `SELVEDGE_MQTT_PASSWORD=demo selvedge run`.
For this Docker workspace: `selvedge run`.
