# Kyubi: setup and first run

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
Browse in Kyubi → choose collection → review meaning → apply
    │
    ▼
Read and store values → publish approved signals → MQTT Explorer
```

The TUI configures the workflow. `kyubi run` collects values. Excel is an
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
git clone https://github.com/gallarus-industry-solutions/gis.kyubi.git "$HOME/Desktop/Rosettalight"
cd "$HOME/Desktop/Rosettalight"
```

Build and install the `kyubi` command in one step:

```sh
cargo install --path crates/kyubi-bin --locked --debug --force
kyubi --help
```

This first build can take time. Cargo uses the toolchain pinned in
`rust-toolchain.toml`. Repeat the install command after pulling code changes to
update the executable on PATH. Installing the executable does not erase demo state.

Prepare a Python environment outside the project:

```sh
python3 -m venv "$HOME/kyubi-demo-python"
"$HOME/kyubi-demo-python/bin/pip" install -r tools/batch-demo/requirements.txt
```

You only need to repeat the dependency install when requirements change.

## 3. Create fresh batch-demo data

Run from the project folder:

```sh
python3 tools/batch-demo/prepare.py "$HOME/kyubi-walkthrough" --lines 2 --mqtt-port 18830
```

Expected: it prints `/Users/your-name/kyubi-walkthrough`.

This creates two simulated batch lines, U200 and U300, with 30 signals in total.
MQTT is configured before the first apply. Nothing is collected yet.

The folder must be new. If it already exists, resume it using section 13, or
choose a different folder name consistently throughout the following steps.
Do not delete an existing demo just to repeat the walkthrough.

## 4. Terminal A: start the OPC UA simulator

Open a terminal tab and leave this command running:

```sh
"$HOME/kyubi-demo-python/bin/python" "$HOME/Desktop/Rosettalight/tools/batch-demo/simulator.py" \
  --signals "$HOME/kyubi-walkthrough/signals.json" --port 50020
```

Expected:

```text
READY: 2 batch lines, 30 signals, OPC UA port 50020
U200: ... Fill | U300: ... Heat
```

The simulator changes values and phases. Kyubi has not started collecting.
This is an illustrative process, rather than a calibrated plant simulation.

## 5. Terminal B: start the MQTT broker

Open another tab. Create the local broker configuration once:

```sh
cat > "$HOME/kyubi-walkthrough/mosquitto.conf" <<'CONF'
listener 18830 127.0.0.1
allow_anonymous true
persistence false
CONF
```

Start it and leave this tab running:

```sh
"$(brew --prefix)/sbin/mosquitto" -c "$HOME/kyubi-walkthrough/mosquitto.conf" -v
```

Expected: `Opening ipv4 listen socket on port 18830` and `running`.

This broker accepts local connections without authentication and keeps no data
after it stops. It is a local demonstration configuration. Kyubi's stored log
is separate and persists in the demo folder.

## 6. Terminal C: select the workspace and browse

Open a third tab. These commands work from any folder:

```sh
kyubi workspace use "$HOME/kyubi-walkthrough"
kyubi workspace current
kyubi open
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

Connect before starting Kyubi so you can observe Sparkplug birth messages.
The Explorer's Publish controls are not needed for this demo.

Alternatively, open a fourth terminal tab for readable JSON messages:

```sh
mosquitto_sub -h 127.0.0.1 -p 18830 -t 'kokonoe/#' -v
```

Back in Terminal C, start Kyubi:

```sh
KYUBI_MQTT_PASSWORD=demo kyubi run
```

The generated batch configuration expects that environment variable. `demo` is
just a demonstration value for our local broker, not a Mac or GitHub password.

Expected startup: **30 channels, 4 mapped, 26 unmapped**. Later, the status should
show the device connected and values sealed. Leave this tab running.

In MQTT Explorer, expand:

```text
kokonoe / gis / pbg / mixing-area
  u200 / tk-201 / level / state
  u200 / tk-201 / temperature / state
  u300 / tk-301 / level / state
  u300 / tk-301 / temperature / state
```

Click a `state` topic to read its JSON. `spBv1.0` carries Sparkplug birth and data
messages; their binary payloads may look unreadable in a generic MQTT viewer.
`kokonoe-meta` carries status and recovery information.

**Checkpoint:** the source, stored log and MQTT outputs now work together.

## 12. Inspect the plant model, ontology and stored values

In another terminal, while the collector runs:

```sh
kyubi workspace current
kyubi model show
kyubi ontology show
kyubi read --last 10
```

- **Model:** the actual approved plant structure, initially the two tanks.
- **Ontology:** the vocabulary of equipment classes, measurements and relationships.
- **Read:** readings already stored in the log, with timestamps and quality.

### Optional: publish the batch context too

1. Run `kyubi open` in another terminal.
2. In the tree, open **R-201 under U200**.
3. Highlight **batch-id**, press **`y`**.
4. Highlight **recipe-name**, press **`y`**.
5. Highlight **phase**, press **`y`**.
6. Press **`s`**, then **`a`**. Check **7 Yes, 7 eligible, 30 collected**.
7. Press **`y`**, then **`q`**.
8. Stop the collector with **Ctrl+C**, then restart it:

```sh
KYUBI_MQTT_PASSWORD=demo kyubi run
```

MQTT Explorer now shows `u200 / r-201 / batch-id`, `recipe-name` and `phase`.
These are separate signals. Automatic timestamp-based association of every reading
with its batch and phase is outside the current demo.

## 13. Stop cleanly and resume later

First press **Ctrl+C once in Terminal C**, the collector. Wait for **Stopped**.
Then verify the stored log:

```sh
kyubi verify
kyubi read --gaps --last 5
```

Startup after a pause and orderly stopping can record downtime markers per channel.
A gap is an explicit interval without observations, not a count of lost values.
Inspect its cause before interpreting it as a fault.

After Kyubi stops, press **Ctrl+C** in the simulator and broker tabs. You can
also stop the optional subscriber. Keep the demo folder.

**Next session:** repeat the simulator command in section 4 and the broker start
command in section 5. Do not regenerate the folder or overwrite its configuration.
Then, in another terminal:

```sh
kyubi workspace use "$HOME/kyubi-walkthrough"
KYUBI_MQTT_PASSWORD=demo kyubi run
```

The mapping, collection choices and log survive. Reopen `kyubi open` whenever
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
KYUBI_NERD_FONT=1 kyubi open
```

Remove the variable if you see missing-character boxes. No special font is
required for the standard Unicode or ASCII tree.

## 15. Optional Excel round trip

Save with `s`, exit the TUI with `q`, then:

```sh
kyubi export "$HOME/kyubi-walkthrough/review.xlsx"
```

Open that file in Excel. **Tags / Use it?** controls mapping approval; the separate
**Collection / Collect?** sheet controls collection. The example row is not a source
tag. Leave source identities and hidden context sheets intact.

Save and close Excel. Preview, then retain the edits for the TUI:

```sh
kyubi import "$HOME/kyubi-walkthrough/review.xlsx"
kyubi import "$HOME/kyubi-walkthrough/review.xlsx" --save
kyubi open
```

Alternatively, `--yes` applies the combined revision instead of retaining it.
A stale workbook is refused; re-export if the draft or stored revision changed.
You do not need Excel to complete either demo.

## 16. Where everything is stored

| Location | Contains |
|---|---|
| `$HOME/Desktop/Rosettalight` | Project source code |
| `$HOME/kyubi-demo-python` | Python environment |
| `$HOME/kyubi-walkthrough/channels.toml` | Source, runtime paths and MQTT settings |
| `$HOME/kyubi-walkthrough/state/raw/` | Recorded values and gap records |
| `$HOME/kyubi-walkthrough/state/workspace-draft.json` | Saved TUI draft |
| `$HOME/kyubi-walkthrough/state/equipment-templates.json` | Captured equipment patterns |
| `$HOME/kyubi-walkthrough/state/mapping.csv.bundles/` | Applied mapping/collection revisions |

The active mapping is inside the bundle named by `mapping.csv.bundles/current`.
There need not be a standalone `state/mapping.csv` file. Use **`kyubi check`**
to check the active stored mapping instead of guessing its path. Its internal file
may show a legacy-export warning; importing an older external file still needs
its own protection/confirmation.

The remembered workspace lives under `$HOME/.config/kyubi`, or XDG_CONFIG_HOME
when set. `kyubi workspace forget` clears that selection and preserves all data.

## 17. Try the Docker OPC UA source

This uses separate state and a different edge name. Stop `kyubi run` before
switching workspaces. Keep the broker on port 18830 running. The Python simulator
can stop; Docker supplies this trial's source.

Docker Desktop must be running. Check for the container we previously used:

```sh
docker ps -a --filter name=kyubi-demo-plc --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}'
```

- If it is **Up** on port 50000, reuse it.
- If it exists but is stopped, run `docker start kyubi-demo-plc`.
- If it does not exist, create it:

```sh
docker run -d --name kyubi-demo-plc -p 127.0.0.1:50000:50000 \
  mcr.microsoft.com/iotedge/opc-plc --pn=50000 --autoaccept --unsecuretransport
```

Create a NEW demo folder, then its configuration. Stop if `mkdir` says it exists;
resume the existing workspace instead of overwriting its configuration.

```sh
mkdir "$HOME/kyubi-docker-walkthrough"
```

```sh
cat > "$HOME/kyubi-docker-walkthrough/channels.toml" <<CONF
[edge]
id = "docker-demo"
enterprise = "gis"
site = "pbg"
standards = ["isa95"]
ontology = "$HOME/Desktop/Rosettalight/ontology/ont-001.json"
state_dir = "$HOME/kyubi-docker-walkthrough/state"
log_dir = "$HOME/kyubi-docker-walkthrough/state/raw"

# Sources are installed packages, configured below through connections template.

[kokonoe]
enabled = true
publish_unmapped = false
sparkplug_group = "plant"
sparkplug_edge_node = "docker-demo"
shutdown_timeout_ms = 3000

[[kokonoe.broker]]
host = "127.0.0.1"
port = 18830
CONF
```

Then install the source package and complete its pinned candidate through
`connections template`, `review`, `test` and `apply`; see
[adapter setup](adapter-connection-setup.md) and the
[native package walkthrough](../connectors/native-opcua/README.md).

```sh
kyubi workspace use "$HOME/kyubi-docker-walkthrough"
kyubi open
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
kyubi run
```

No password environment variable is required by this Docker configuration.
MQTT Explorer should show four signals under:

```text
kokonoe / gis / pbg / simulation / basic / opc-simulator
```

Our location/equipment labels describe a logical test group, rather than context
supplied by the server. Stop with Ctrl+C, then `kyubi verify`. The same collection,
review, storage and publication workflow works with both OPC UA sources.

## Troubleshooting

| What you see | What to do |
|---|---|
| `kyubi: command not found` | Run `. "$HOME/.cargo/env"`; check `command -v kyubi`. |
| `./target/debug/kyubi` not found from `~` | Use the installed `kyubi` command. Relative paths depend on your current folder. |
| Existing folder refused | Resume it, or choose a fresh name. Do not overwrite its state. |
| Port already in use | A simulator/broker may already be running. Reuse it, or stop the old process in its own terminal. |
| No signals yet | Select the configured connection and press Enter to browse. |
| Unassigned / Low confidence | Supply real context, or keep Not sure. Do not invent plant equipment. |
| Hidden selections | `*` replaces selection with exactly the visible branch/filter; check the counts. `c` clears selection. |
| Only `$SYS` in MQTT Explorer | Check `kyubi run` is running, the workspace is correct, and there are eligible Yes mappings. |
| MQTT Explorer uses `test.mosquitto.org` | Change Host to `127.0.0.1`, Port to `18830`. |
| Password environment variable missing | For the generated batch demo, use `KYUBI_MQTT_PASSWORD=demo kyubi run`. |
| Configuration changed; refresh/apply required | Stop run. Preserve the old draft, reopen a fresh review and reapply. See configuration recovery. Configure MQTT before first apply. |
| Stored mapping file not found | Use `kyubi check`; mapping files live in revision bundles. |
| Old data still appears in MQTT Explorer | Repeated batch demos reuse topic paths. Inspect timestamps; restart our nonpersistent broker for a clean view. The Docker trial uses the separate simulation branch. |
| Security mode None warning | Expected for these local simulators. The guide intentionally acknowledges their insecure transport. |

## Daily command card

```sh
kyubi workspace current
kyubi open
kyubi check
kyubi model show
kyubi ontology show
kyubi read --last 10
kyubi verify
```

For the generated batch workspace: `KYUBI_MQTT_PASSWORD=demo kyubi run`.
For this Docker workspace: `kyubi run`.

---

## Connection-first batch-line walkthrough

Run the previously prepared batch simulator in its own terminal:

```sh
cd "$HOME/kyubi-live-demo/batch-line"
./simulate
```

From the Kyubi repository, open the workspace directly:

```sh
cargo run -p kyubi-bin -- \
  --config "$HOME/kyubi-live-demo/batch-line/channels.toml" \
  --state "$HOME/kyubi-live-demo/batch-line/state" \
  workspace open --by leovin
```

1. Choose `batch-plc` and press Enter. Wait for the metadata summary. Esc cancels.
   The simulator has 30 signals. The screen has not started collecting readings.
2. The generated connection starts with no collection channels. Select all 30
   signals with `*`, then `b` / Enable collection / Enter / `y`. Save with `s`.
   Collection selection does not mean the collector is currently running.
3. Press `/`, type `u200`, Enter. This shows one line's 15 rows. Press `*` to
   select those exact filtered rows. The selected count is explicit.
4. Press `b`. Quick collection and mapping actions retain one confirmation.
   Choose Edit fields together to stage Site, Area, Process unit, Equipment and
   Class in one form. Tab moves fields; Enter edits a value; `c` explicitly clears
   and `k` keeps a field. Enter stages text and keeps the form open. F2 previews
   all staged changes; `y` updates the selected draft rows once. Esc returns to
   the form, or cancels without applying edits. These field edits do not approve
   signals. `Space` selects one row; `g` selects the full focused equipment.
5. Review the 13 known signals in each line. Row `y` answers Yes; `n` answers No;
   `u` leaves Not sure. For Channel07, keep Not sure until its meaning is explained.
   Say No to spare mappings without silently disabling their collection. Use the
   bulk menu separately if you also want their collection off.
6. `Enter`/`e` opens the semantic editor; Up/Down/Tab selects a field, Enter/e
   starts editing, Backspace removes text, Enter accepts. Source identity stays
   read-only. Site, Area, Process unit and Class are also available individually.
   The focused-row editor never changes other selected rows.
7. Clear search with `/`, Backspace repeatedly, Enter. `f` cycles answer filters.
   Selection persists across filters; the header shows hidden selected rows. `c`
   clears selection. `*` replaces it with the current filtered set.
8. `s` saves the retained workspace. Quit/reopen to verify answers and collection
   choices survive. Saving never starts collection or applies a revision.
9. `a` validates the WHOLE workspace, including hidden rows, and previews both
   mapping and collection changes. Scroll with j/k/PgDn. Confirm with `y` only
   after reviewing the counts and changes. Stale/error overlays have no apply key.
10. After successful apply, quit and start/restart collection in another terminal:

```sh
cargo run -p kyubi-bin -- \
  --config "$HOME/kyubi-live-demo/batch-line/channels.toml" \
  --state "$HOME/kyubi-live-demo/batch-line/state" run
```

The existing broker must be running and KYUBI_MQTT_PASSWORD set to the local
publisher password (`kyubi-dev` in the prepared demo). Watch JSON and Sparkplug
using the earlier broker instructions. Only approved AND collected signals qualify
for mapped-only publication. Raw collection may include unresolved signals.

The retained draft and diagnostics are `state/workspace-draft.json` and
`state/workspace.log`. Unsaved quit is guarded; there is no autosave. External
edits are refused on save. If a retained draft is invalid or its bases are stale,
keep a backup before moving it aside and reopening from current state; automatic
rebase is not implemented. Existing Excel/CSV commands remain available, while
Excel collection interchange and equipment templates are the next milestone.

### Optional Excel round-trip

Save with `s`, quit the TUI, then run the same config/state prefix with:

```sh
kyubi workspace export-book --out workspace.xlsx
# Edit Tags/Equipment summary and the independent Collection sheet in Excel.
kyubi workspace import-book workspace.xlsx           # preview only
kyubi workspace import-book workspace.xlsx --save    # retain, then reopen TUI
# OR --yes to apply after reviewing the preview; restart run afterwards.
```

Do not remove source rows or edit hidden context. Mapping No does not stop
collection. A newer TUI save makes the old workbook stale; re-export rather than
forcing it. Old mapping-only workbooks still use mapping import.

### Reuse reviewed equipment on the second line

Review the known U200 fields Yes first. Focus one U200 equipment, press `t`, choose
Capture and enter a distinct pattern name. Only that equipment's Yes roles are
stored. Repeat for tank, pump, reactor and valve if desired. Focus the corresponding
U300 equipment, press `t`, choose the saved pattern and inspect every outcome.
Accept with `y`: compatible proposals remain Not sure, collection stays unchanged,
and missing/ambiguous/reviewed/incompatible fields are not overwritten. Review the
proposals before answering Yes. Existing source addresses and U300 place remain.
Pattern capture persists separately; `s` still saves the workspace draft.

#### Connection or publisher configuration changes after apply

`run` pins the complete applied configuration, including publisher settings. If
that file changes, run refuses until an engineer reviews and applies a fresh
workspace. Edit commands validate the existing source catalog against the new
configuration, while run continues to reject the old digest.

A retained draft still carries its original configuration and both opening bases.
Keep that file as a named backup, then reopen `workspace open` and browse the
connection to create a fresh draft from the active stored mapping and collection.
Review and apply the fresh draft before restarting run. Unsaved or unapplied
edits remain in the backup and require explicit reconciliation. Older Excel
exports remain stale; re-export after the fresh review. Never modify a bundle's
collection digest or current pointer by hand.

For the batch demo, configure MQTT before the first workspace apply when possible.

Short command setup: Workspace shortcuts.

#### Structured terminal workspace

The left pane groups the draft catalog by connection, site, area, process unit
and equipment. This is the engineering hierarchy in the mapping draft, including
unreviewed suggestions, rather than a claim about the OPC UA server's folder tree.
Use Up/Down to navigate, Left/Right to collapse or expand and Enter to show that
branch's signals. Enter on an empty connection browses it; `r` refreshes metadata.
Choose a connection node to return to its complete catalog. Search and status
filters intersect the chosen branch. Navigating never changes mapping answers or
collection choices.

The connected tree uses branch guides to make ancestry visible. The right pane
stacks the signal table above a tabbed inspector, approximately 61.8/38.2 by height
subject to readable minimum sizes. Inspector pages separate Meaning, Source and
Review. `[` / `]` change pages from either main pane. `i` expands the inspector;
Left/Right switches its tabs and j/k scrolls. On small terminals the inspector
shows a compact summary, with full details available in the expanded view.

`*` replaces the selection with exactly the visible signals in the active branch
and filters. Existing selections can remain hidden when changing branches; their
count stays visible in the table title and bulk confirmation. No operation
silently applies only to the visible subset of an existing selection.

One semantic ANSI palette supplies every screen: cyan for navigation and shared
accents, green for Yes/high confidence, yellow for uncertainty, red for No/errors,
bold terminal-default text for headings, with the terminal's own foreground and
background preserved. Labels and reversed selection remain with NO_COLOR or an
ASCII locale. Unicode terminals use rounded borders and ▸/▾ branch controls;
ASCII terminals keep + borders and >/v. An unbrowsed connection says Not browsed,
rather than displaying an unexplained zero.

The shared form defaults every field to Keep unchanged, preserving mixed values.
Set requires nonblank text; removing a value requires explicit Clear. The preview
shows only changed fields and lists what stays unchanged. It freezes complete
source identities and before-values, including hidden selections. Any target or
row change refuses the complete edit instead of applying part of it. Confirmation
edits the draft only; `s` saves and `a` performs whole-workspace validation and
activation. Clearing a required field can leave a draft incomplete until corrected.

Visual references: Lazygit pane focus and Charm Huh staged forms informed the
interaction design. The implementation stays in Ratatui and adds no image or
icon-font dependency.

#### Optional Nerd Font glyphs

Standard Unicode branch controls and ASCII fallbacks remain the default. If your
terminal already uses a Nerd Font Mono, opt in to semantic connection/site/folder/
unit/equipment glyphs with:

```sh
KYUBI_NERD_FONT=1 kyubi open
```

This changes rendering only and installs no fonts. Remove the variable to return
to standard glyphs if your terminal shows missing-character boxes. ASCII locales
always disable private-use icons. The glyph reference is the official Nerd Fonts
cheat sheet: https://www.nerdfonts.com/cheat-sheet .

Coloured mode keeps terminal-default backgrounds on bars and panels; only focused
selections intentionally invert the accent colour. Tabs use underline and weight
instead of filled backgrounds. Labels use one-cell panel padding, two-space column
gaps and a single blank line between header/content sections. NO_COLOR keeps
non-colour emphasis. Snapshot coverage includes 80x24 and 160x50, all inspector
pages, optional icons and the ASCII fallback.


---

## Selected workspace and short commands

Select a directory containing channels.toml once:

```sh
kyubi workspace use "$HOME/kyubi-batch-demo"
kyubi workspace current
kyubi open
kyubi export review.xlsx
kyubi import review.xlsx             # preview only
kyubi import review.xlsx --save      # retain for the TUI
kyubi import review.xlsx --yes       # apply the combined revision
kyubi check                         # check the actual active bundle, no guessed filename
kyubi run
kyubi read --last 10
kyubi verify
```

These shortcuts call the existing workspace and mapping implementations. The
long-form commands remain available. A selected workspace applies from any shell
directory and prints its directory on stderr. Workbook filenames remain relative
to the shell's current directory. Explicit --config bypasses the selection;
explicit --state overrides its state directory. `workspace forget` clears only
the selection, never the project or its data.

The selection lives in XDG_CONFIG_HOME/kyubi/active-workspace.json, or
HOME/.config/kyubi/active-workspace.json. Selection requires absolute runtime
state and log directories so changing shell directories cannot select another
log. Existing explicit --config commands retain their existing path semantics.
The executable must be on PATH to invoke it as `kyubi`.

Runtime certificate, credential and other `_file`/`_dir` references also require
absolute paths. Selection and every subsequent command validate portability; an
invalid or missing selected configuration fails rather than falling back to the
current shell directory's data. The ontology path already resolves relative to
its configuration file.
