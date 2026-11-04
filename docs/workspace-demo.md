# Connection-first batch-line walkthrough

Run the previously prepared batch simulator in its own terminal:

```sh
cd "$HOME/selvedge-live-demo/batch-line"
./simulate
```

From the Selvedge repository, open the workspace directly:

```sh
cargo run -p selvedge-bin -- \
  --config "$HOME/selvedge-live-demo/batch-line/channels.toml" \
  --state "$HOME/selvedge-live-demo/batch-line/state" \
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
cargo run -p selvedge-bin -- \
  --config "$HOME/selvedge-live-demo/batch-line/channels.toml" \
  --state "$HOME/selvedge-live-demo/batch-line/state" run
```

The existing broker must be running and SELVEDGE_MQTT_PASSWORD set to the local
publisher password (`selvedge-dev` in the prepared demo). Watch JSON and Sparkplug
using the earlier broker instructions. Only approved AND collected signals qualify
for mapped-only publication. Raw collection may include unresolved signals.

The retained draft and diagnostics are `state/workspace-draft.json` and
`state/workspace.log`. Unsaved quit is guarded; there is no autosave. External
edits are refused on save. If a retained draft is invalid or its bases are stale,
keep a backup before moving it aside and reopening from current state; automatic
rebase is not implemented. Existing Excel/CSV commands remain available, while
Excel collection interchange and equipment templates are the next milestone.

## Optional Excel round-trip

Save with `s`, quit the TUI, then run the same config/state prefix with:

```sh
selvedge workspace export-book --out workspace.xlsx
# Edit Tags/Equipment summary and the independent Collection sheet in Excel.
selvedge workspace import-book workspace.xlsx           # preview only
selvedge workspace import-book workspace.xlsx --save    # retain, then reopen TUI
# OR --yes to apply after reviewing the preview; restart run afterwards.
```

Do not remove source rows or edit hidden context. Mapping No does not stop
collection. A newer TUI save makes the old workbook stale; re-export rather than
forcing it. Old mapping-only workbooks still use mapping import.

## Reuse reviewed equipment on the second line

Review the known U200 fields Yes first. Focus one U200 equipment, press `t`, choose
Capture and enter a distinct pattern name. Only that equipment's Yes roles are
stored. Repeat for tank, pump, reactor and valve if desired. Focus the corresponding
U300 equipment, press `t`, choose the saved pattern and inspect every outcome.
Accept with `y`: compatible proposals remain Not sure, collection stays unchanged,
and missing/ambiguous/reviewed/incompatible fields are not overwritten. Review the
proposals before answering Yes. Existing source addresses and U300 place remain.
Pattern capture persists separately; `s` still saves the workspace draft.

### Connection or publisher configuration changes after apply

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

Short command setup: [Workspace shortcuts](workspace-shortcuts.md).

### Structured terminal workspace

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

### Optional Nerd Font glyphs

Standard Unicode branch controls and ASCII fallbacks remain the default. If your
terminal already uses a Nerd Font Mono, opt in to semantic connection/site/folder/
unit/equipment glyphs with:

```sh
SELVEDGE_NERD_FONT=1 selvedge open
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
