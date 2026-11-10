# ADR 0009: ISA-95 and ISA-88 mapping

> **Current reading (2026-11-08):** CSV/XLSX, mapping provenance, optional standard layers and
> shared review implemented; 0017/0019/0020 refine ontology and connection workspace. Original
> API/design-page promises are not shipped HTTP/web features. Arbitrary company-schema
> import/mapping remains roadmap work.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

> **Adapter-name contract (task 002):** `tag_name` is optional technical metadata
> supplied by the source adapter. It is distinct from the human `display_name`.
> Mapping suggestions, diffs and workbook keys consume that name; an absent name
> falls back to the complete address. Shared mapping code never parses addresses.

- **Status:** Proposed
- **Date:** 2026-10-30
- **Milestone:** M3 (spreadsheet export and import, context in the API);
  later: the KairOS Design page

## Context

A reading is identified by its channel: device, protocol and address, for
example `opc-plc` / OPC UA / `nsu=...;s=Tank1.Level` (ADR 0002). That is
exact, but it is not how a plant talks about its data. People ask for "the
level of tank TK-201 in unit U200 of the salts area", and during a batch,
"in batch 4711, phase Heat".

Two standards name these things:

- **ISA-95** (equipment hierarchy): enterprise, site, area, unit (work
  unit), equipment. ADR 0006 already builds MQTT topics from it
  (`enterprise/site/area/unit/equipment/signal`) and assumes a per-channel
  mapping that does not exist yet.
- **ISA-88** (batch control): a batch runs on a unit, with a recipe, and
  moves through operations and phases. The PLC usually exposes the current
  batch id, recipe, operation and phase as ordinary tags.

Who fills in the mapping: process and automation engineers. They work in
spreadsheets, often hundreds of tags at a time, and hand files between
contractors and the plant. TOML is the wrong tool for them: one typo breaks
the whole file, and nobody reviews 500 `[[channel]]` blocks.

The mapping must not weaken what Kyubi guarantees. A reading is sealed
and hashed when it arrives (ADR 0002). Names change (a unit is renamed, a
tag was put under the wrong equipment), and the sealed record must not.

## Decision

### The mapping is context, not part of the record

- The mapping is kept **outside the sealed reading and its hash**. Records
  and the hash chain are unchanged by it; `ChannelId` stays the identity.
- Fixing a mapping never edits a record (append only). From then on, the
  API and Kyubi Host show the new names; old records keep their `ChannelId`,
  which is what the chain proves.
- **The API returns the mapping with each row** (M3): the ISA-95 path, the
  unit of measure, min and max, and the batch context (below). **Kyubi Host
  publisher uses the path as the MQTT topic** (M6, ADR 0006), and its
  segment rules apply here too.

### One row per channel, in a spreadsheet

The mapping is a CSV file, one row per channel, which any spreadsheet opens
and saves. Columns:

| Column | Meaning | Rules |
|---|---|---|
| `device` | The device's id in `channels.toml` | Must exist |
| `address` | The channel's address, as in `channels.toml` | Must be a configured channel of that device |
| `site`, `area`, `unit`, `equipment` | ISA-95 parts | Each required; lowercase `[a-z0-9-]`, as ADR 0006 |
| `signal` | The signal's name on the equipment | Required; same rule |
| `uom` | Unit of measure, e.g. `degC`, `bar`, `m3/h` | Optional, free text, at most 32 characters |
| `min`, `max` | Engineering range | Optional numbers; `min` ≤ `max` |
| `batch_role` | ISA-88 role: `none`, `batch_id`, `recipe`, `operation`, `phase` | Empty means `none` |

The enterprise is set once per edge in `channels.toml` (`[edge]`), not per
row. The full path is `enterprise/site/area/unit/equipment/signal`.

### Export: suggestions from the browse tree

`kyubi-bin mapping export --device <id> [--out <file>]` browses the
device (read only, as `browse`; it never subscribes) and writes the CSV:

- One row per variable found, with `device` and `address` filled in.
- **Suggested parts already filled in from the browse tree**, as separate
  columns: the variable's own name becomes `signal`, its parent folder
  `equipment`, and the folders above it `unit`, `area` and `site`, nearest
  first. Each name is turned into a valid segment (lowercased, other
  characters replaced by `-`). A part that cannot be guessed (the tree is
  too shallow) is left empty, never invented.
- `uom`, `min` and `max` are filled from the node's `EngineeringUnits` and
  `EURange` properties when the server has them; otherwise empty.
- `batch_role` is empty (`none`).
- Rows for channels already mapped keep their current values, so exporting
  again after a change in the PLC does not lose the engineers' work.

The engineers correct the suggestions in the spreadsheet, delete rows they
do not want, and import it.

### Import: every row checked, problems in plain English

`kyubi-bin mapping import <file>` checks **every row** and reports
**every problem**, not just the first, each naming the **row number and the
tag** (`device` and `address`), in plain English. Nothing is stored unless
the whole file is valid. For example:

```
row 14 (plc-salts-01, ns=3;s=TK201.Level): `unit` is empty.
row 15 (plc-salts-01, ns=3;s=TK201.Temp): "TK 201" is not a valid name; use lowercase letters, digits and dashes, e.g. "tk-201".
row 22 (plc-salts-01, ns=3;s=TK202.Level): the path gis/pbg/salts/u200/tk-201/level is also used by row 14; each path must be unique.
row 30 (plc-salts-01, ns=3;s=FT301.Flow): min 50 is above max 10.
row 41 (plc-salts-01, ns=3;s=U200.BatchId): batch role batch_id needs a unit, and `unit` is empty.
row 42 (plc-salts-01, ns=3;s=U200.Phase): unit u200 already has a phase tag (row 38); a unit has at most one tag per batch role.
row 57 (plc-salts-01, ns=3;s=Old.Tag): this channel is not in channels.toml.
```

Checked: required parts present; segment rules; unique paths; a channel
mapped at most once; numbers that parse; `min` ≤ `max`; known batch
roles; a batch role only with a unit, and at most one tag per role and
unit; device and channel exist. The rules are a pure function in core
(below), so the export, the import and the later endpoint apply the same
ones.

### Batch context (ISA-88)

- Tags with a batch role describe their **unit**: `batch_id`, `recipe`,
  `operation`, `phase`.
- **A reading on a unit carries that unit's current batch and phase as
  context**: for each role, the value of the unit's role tag in the latest
  reading of that tag **at or before the reading in the log** (by id).
  Because it is computed from the log in order, it is the same on every
  replay, and the same on the edge and in the cloud (ADR 0004).
- Like the mapping, this context is derived and not sealed: it is computed
  when rows are served or published, from sealed records.
- An empty batch id (between batches) means no batch; a `DataGap` on a
  batch-role tag makes the context unknown until its next reading, rather
  than silently keeping the old batch.

### Architecture

- **Core** (pure, no I/O): the mapping types (`ChannelMapping`,
  `Isa95Path`, `BatchRole`, `EngineeringRange`), the validation rules
  returning every problem with its row and tag, the browse-tree
  suggestions, and the batch context as a pure fold over records. A small
  port, `MappingReader`, gives the current mapping to the outputs.
- **Adapters:** CSV reading and writing is an adapter; `kyubi-api` and
  Kyubi Host depend on `MappingReader`, not on the CSV.
- **kyubi-bin** wires it in and has the `mapping export` and `mapping
  import` commands.
- **Storage in M3:** the imported mapping is a file next to `channels.toml`
  (`config/mapping.csv`), loaded and checked at startup with the same rules.
- **Versioned bundle:** the mapping and the site rules are stored together. Each
  import writes a new folder `mapping.csv.bundles/NNNN/` (`mapping.csv`,
  `site-rules.csv`) and then switches the one-line `current` file by an atomic
  rename; the previous bundle is kept, and an interrupted import leaves it as
  the current one. A store with no `current` file is the older side-by-side
  layout and is read as it is. The new bundle's files and directory entries are
  flushed to disk before `current` is switched, so a crash never leaves
  `current` naming a bundle whose files are missing.
- **One recoverable transaction:** activating the new bundle and sealing the
  import's history record must agree — exactly one history event per activated
  bundle. Before it activates, an import writes a marker
  (`mapping.csv.bundles/import.pending`) naming the staged bundle, a digest of
  its contents and the exact history record; it then switches the bundle in,
  seals the record, and removes the marker. The next import, under the store
  lock, finishes an interrupted one: it completes the activation if needed and
  seals the record only if the history does not already end with it. The state
  folder (and so the lock) is created on the first import; a `check` never
  creates it and stays read-only.
- **Visible cells are authoritative:** the workbook's hidden Technical sheet
  holds only technical identifiers (address, device, ...), never a value that
  could override a cell the engineer sees; a cleared cell is imported as cleared.
- **Site rules:** only an explicit Yes applies; a blank or invalid "Use it?"
  is an error on import, and the import lists the tags each new rule affects.
  A spare or diagnostic tag is exported as Not sure with the note
  "Suggest No: ...", never as No.

### Later: the KairOS Design page

The same mapping, edited in KairOS's Design page:

- Click a machine, see its tags with the suggested parts, and confirm or
  correct them.
- A batch section per unit, to pick its `batch_id`, `recipe`, `operation`
  and `phase` tags.
- A bulk table for first setup: the spreadsheet's columns, with paste.

KairOS does this through a **Kyubi mapping endpoint** on the separate
admin listener (README section 8; never on the read-only data API), which
applies the same core rules and **records who changed what, and when**, as an
append-only history of mapping changes (a correction is a new entry). The
CSV export and import stay, for offline work and bulk changes.

## Consequences

- Engineers map hundreds of tags in a tool they know, starting from
  suggestions instead of an empty file, and get every problem at once,
  with row numbers they can find.
- Kyubi Host (M6) gets its topics, and KairOS gets names, units, ranges and
  batch context with every row, without changing a single sealed record.
- Renaming is cheap and safe; but an old record is shown under today's
  names. If "what was this called at the time" is needed, the mapping
  history (later) answers it.
- One more file to keep in step with `channels.toml`: a channel without a
  mapping is served without context (and not published to Kyubi Host), and
  startup warns about it; a mapped channel that is not configured is an
  error.
- `min` and `max` become the natural source for the Range check (README
  section 7) when it lands, instead of a second copy in `channels.toml`.

## Alternatives considered

- **The mapping in `channels.toml`.** One file, but not a tool engineers
  use, and one typo stops startup for every channel.
- **Excel `.xlsx`.** Richer, but a binary format with a heavy parser; CSV
  opens in every spreadsheet and diffs in git.
- **The mapping inside the sealed record.** Names would be proven, but a
  rename would need new records or would leave old ones with wrong names;
  and the hash would depend on something that changes for reasons
  unrelated to the measurement.
- **Automatic mapping only.** Browse names are suggestions; PLC folders
  rarely match the plant's equipment hierarchy exactly.
- **Batch context sealed into each reading.** Would fix it at receipt
  time, but the connector would need to know other channels' values,
  which breaks "connectors do no naming" and the order of store first.

## Plan: milestone M3a (planned 2026-10-30, no code yet)

One step per commit, each with its tests; the order follows the
dependency rule (core first, adapters after, `kyubi-bin` last).

| Step | Work | Done when |
|---|---|---|
| 1 | **Core types**: `ChannelMapping`, `Isa95Path` (segments checked on construction), `BatchRole`, `EngineeringRange`; the enterprise set once per edge | Types compile; an invalid segment cannot be built; unit and property tests |
| 2 | **Core rules**: one pure function checks every row against the configured channels and returns every problem with its row and tag, as an enum with plain-English `Display` | Each example message in "Import" above comes out word for word; property test: a valid file has no problems, any single broken rule gives exactly that problem |
| 3 | **Core suggestions** from a browse path: signal, equipment, unit, area, site, nearest first; names turned into segments; nothing invented when the tree is too shallow | Unit tests on real `opc-plc` browse paths and on shallow, deep and non-ASCII trees |
| 4 | **CSV adapter**: read and write the mapping file, columns as above, any spreadsheet's output accepted (BOM, quoting, `;` or `,`) | Round trip; files saved by Excel and LibreOffice read back |
| 5 | **`mapping export`**: browse the device (read only, never subscribes), fill suggestions, read `EngineeringUnits` and `EURange` where the server has them, keep rows already mapped | Against `opc-plc`: a CSV with every variable; exporting again after edits keeps the edits; the read-only proof (ADR 0008) still holds |
| 6 | **`mapping import`**: check the whole file, report every problem, store nothing unless all is valid; write `config/mapping.csv` atomically | Golden test of the error report; an invalid file leaves the stored one untouched |
| 7 | **Startup and the `MappingReader` port**: the stored mapping loaded and checked with the same rules; unmapped channels served under their raw names, marked unmapped (ADR 0006, 0014) | Outputs read names through the port only; architecture test |
| 8 | **Batch context**: a pure fold over records in log order (latest role-tag value at or before each reading; a gap on a role tag makes it unknown) | Property test: the same context on every replay and from any starting point after a checkpoint; gap cases |
| 5c | **Spreadsheet as `.xlsx`**: `mapping export` and `import` also read and write a two-sheet workbook, **Equipment** and **Signals**, with drop-downs for `equipment_class` and `signal_property` from ONT-001, `status` and `batch_role`; row colours by `status` (suggested, confirmed, ignore); an **Instructions** sheet and an **Allowed values** sheet (the ONT-001 lists with descriptions). `rust_xlsxwriter` writes, `calamine` reads, both in the CSV adapter's crate or a sibling adapter crate, never in core. CSV stays supported and is the format kept in git | A workbook round-trips to the same rows as the CSV; the drop-downs list exactly the ONT-001 values; Excel and LibreOffice open it |
| 9 | **Docs**: README, this ADR's "As built", status to Accepted | Reviewed |

### Decisions for M3a (decided 2026-10-30)

These settle the open decisions listed when M3a was planned. Where one
differs from the text above, this section wins.

1. **Enterprise:** a new `[edge] enterprise = "..."` key in `channels.toml`, not a CSV column.
2. **CSV dependency:** the `csv` crate.
3. **An invalid stored mapping at startup:** start with every channel unmapped and raise a critical alarm; never refuse to start (store first, silence is explicit).
4. **Mapping history:** an append-only, hash-chained `<edge>/mapping` log in M3a, not deferred to the admin listener. Resolves open question 2. The log is a sealing log like any other (ADR 0004); a new mapping is a new record, never an edit.
5. **Reload:** `mapping import` takes effect while running, not only on restart; each reload is logged (in the mapping log, and as an event).
6. **Names outside `[a-z0-9-]`:** non-ASCII letters are transliterated (`ä` → `ae`, `ø` → `oe`) when suggesting segments; the original name is kept as the display name.
7. **Batch roles:** the full ISA-88 set: `procedure`, `unit_procedure`, `operation`, `phase`, plus `batch_id` and `recipe`. `batch_role` in the CSV accepts all six (and `none`); a unit has at most one tag per role.
8. **Units of measure:** free text in `uom`, plus an optional UCUM column (`uom_ucum`). Resolves open question 4.

Effect on the plan: step 1 adds the six roles and the display name; step 2
checks `uom_ucum` is well-formed when present; step 4 adds the `csv` crate;
step 6 also appends to the mapping log; step 7 raises the alarm on an
invalid stored mapping; step 5 and 6 use the transliteration in step 3.

### Export review fixes (M3a step 5b, decided 2026-10-31)

From a review of a real export (5,439 rows from `opc-plc`). Where this differs from "Export"
and the table above, this section wins.

1. **Site comes from config, never from the browse tree.** `[edge] site = "..."` (a segment) fills
   `site` on every new row; blank if not set. Area and unit are suggested only when confident: a
   folder name that looks like a unit (`U200`, `Unit 2`, `Line 3`, `Cell 4`) or an area
   (`Area 2`, `Zone B`, `Hall 3`); otherwise blank. Equipment stays the parent folder.
2. **A child's name loses its parent's name as a prefix** (`scalar-static-mass-boolean` under
   `scalar-static-mass` suggests `boolean`), only at a word boundary and only if something
   is left. The original name is kept in `display_name`.
3. **Namespace 0 is left out by default** (the `Server` object and the standard address space),
   with everything below it, so the walk does not spend its node limit there. `--include-server`
   keeps it.
4. **`--root <node>`** exports one branch: browse starts there instead of the device's configured
   root.
5. **Four new columns, after `batch_role`:**

| Column | Meaning | Rules |
|---|---|---|
| `status` | `suggested`, `confirmed` or `ignore` | Export writes `suggested` on new rows and keeps existing values. A file without the column reads as empty |
| `display_name` | The variable's original browse name | Free text; never checked |
| `equipment_class` | Ontology class from ONT-001 (`tank`, `pump`, `reactor`, ...) | Suggested from the parent's `HasTypeDefinition` name or its tag prefix (`TK-201`, `P101`); blank if unsure |
| `signal_property` | Ontology property (`level`, `temperature`, `pressure`, `flow`, ...) | Suggested from the unit, then the signal name, then the ISA-5.1 first letter of a tag (`LT-101`); blank if unsure |

6. **Import (step 6) maps only `status = confirmed` rows.** `suggested` rows are not mapped (and
   reported as a count, not as problems); `ignore` rows are skipped.
7. **The ontology columns are validated against the ONT-001 lists.** An unknown value is a
   warning, not an error: the row is still mapped, and the value is collected as an ontology
   proposal (`check_ontology` in core, pure). Only confirmed rows are checked. The suggestions
   read the same lists, so a suggestion is always a known value.
8. **The ONT-001 lists are a starter set in core** (`Ontology::builtin`) until the document's list
   is available as a file to load; swapping it changes no other code. *Superseded by "Ontology
   file and ignored rows" below.*

### Ontology file and ignored rows (decided 2026-10-31)

1. **ONT-001 is a file**, `ontology/ont-001.json` (version 0.1, our own wording): equipment
   classes and signal properties, each with a one-line description and, where relevant, a
   parent. `[edge] ontology = "<path>"` in `channels.toml` (relative to that file) names it.
   If it is not set, or cannot be read or is invalid, `Ontology::builtin` (the same version 0.1
   lists) is used, with a warning when a path was set. A test keeps the built-in lists equal to
   the file. The file is JSON, checked on load against `ontology/ont-001.schema.json` (built into
   the binary; every problem reported with its place), then for unique names and parents in the
   same list. JSON replaced YAML so the schema is a standard one and `serde_yaml` (unmaintained)
   is no longer a dependency of our crates.
2. **The export runs `check_ontology`** over the rows it writes and prints each warning, so a
   kept, confirmed row with an unknown class or property is reported at once. New suggestions
   come from the same lists and are always known values.
3. **The export never omits silently.** A Variable that cannot be read (for example
   `BadSecurityModeInsufficient`) is written as a row with `status = ignore` and a new last
   column, `reason`, holding the cause. Nodes that have no address to write a row for (not
   Variables, or no `nsu=` address) are listed in the summary with their reason. The export ends
   with a summary: exported, ignored (grouped by reason), kept.

### Spreadsheet as `.xlsx` (M3a step 5c, built 2026-10-31)

- **A sibling adapter crate, `kyubi-mapping-xlsx`** (`rust_xlsxwriter` writes, `calamine` reads), not
  the CSV crate: one responsibility per crate, no adapter depends on another. The CSV stays supported
  and is the format kept in git.
- `mapping export --format csv|xlsx` (default from the `--out` extension, else CSV; a workbook needs
  `--out`). `--keep`, and `--out` if it exists, are read by extension, so re-exporting into a workbook
  keeps the engineers' edits.
- **Sheets:** Instructions; **Equipment** (`site, area, unit, equipment, equipment_class,
  display_name, status`, one row per piece of equipment); **Signals** (`device, address, equipment,
  signal, signal_property, uom, uom_ucum, min, max, batch_role, status, display_name, reason`);
  **Allowed values** (ONT-001 classes and properties with description and parent, `status`,
  `batch_role`).
- **Drop-downs** read ranges of the Allowed-values sheet: `equipment_class` and `signal_property`
  from ONT-001 (a warning, not a stop, as an unknown value is only a proposal, decision 7),
  `status` and `batch_role` (stop). Row colours by `status` (suggested yellow, confirmed green,
  ignore grey); frozen header and filter on both sheets. Drop-downs and colours cover 1000 spare rows.
- **Rows and equipment:** a row carries its equipment's parts, so writing groups them into the
  Equipment sheet and reading joins them back by the Signals `equipment` cell: the name if unique,
  else `unit/equipment`, `area/unit/equipment` or `site/area/unit/equipment`. Row numbers in messages
  are the Signals sheet's. Numbers read back as a person would type them (`1e3` becomes `1000`).
- **Equipment `status`** is a review summary (all signals ignore, all confirmed, else suggested);
  `ignore` on it ignores its signals on read, `confirmed` does not confirm them. Equipment
  `display_name` is a note for people and is not stored (a row has one `display_name`, the signal's).

### One mapping schema (built 2026-10-31)

- **`MappingSchema` v1 in core** (`mapping_schema.rs`) lists every column once: name, sheet
  (Equipment or Signals), position on the sheet, description, type (text, number, enum), allowed-values
  source (ONT-001 classes, ONT-001 properties, `MappingStatus`, `BatchRole`, none) and a width hint.
  The CSV adapter, the workbook adapter (columns, drop-downs, colours, instructions) and the import
  checks take names and types from it. The CSV has each name once, in the order listed; a name on both
  sheets (`equipment`, `status`, `display_name`) is listed once per sheet.
- **Enums carry the lists.** `MappingStatus::ALL` and `BatchRole::ALL` with `description()`; the
  Allowed-values sheet, the drop-downs and the Instructions sheet are generated from them. Block
  positions on the Allowed-values sheet and the drop-down ranges are computed from one layout.
- **Extra columns are kept.** A column the schema does not list lands in `RawMappingRow::extra` (the
  file's order) and is written back after the schema's columns. On the Equipment sheet such a column
  travels as `equipment.<name>`, so it cannot meet a Signals column of the same name.
- **The version is in the file.** CSV: a first row `kyubi_mapping_schema,1.0` (the header is row 2,
  and row numbers in messages stay the spreadsheet's). Workbook: `Schema version 1.0` on the Instructions
  sheet. A file with no version reads as the current one. Another major version is refused with a message
  naming both; a newer minor only adds columns and is read.

### Optional standard layers (decided and built 2026-10-31)

- **`[edge] standards = ["isa95", "isa88", "isa51"]`**, any of the three, default `["isa95"]`. An
  unknown name stops startup with its place. `Standards` and `Standard` live in core.
- **Groups.** Each schema column has a group: WHERE (ISA-95: site, area, process unit, equipment),
  WHAT (ISA-5.1: instrument tag, measures, units, range), BATCH (ISA-88: `batch_role`), DECIDE
  (`status`) and plumbing (device, address). A workbook shows a column if its group's standard is on,
  or a standard that is on requires it (`MappingSchema::for_standards`). CSV keeps every column.
- **Required cells** come from the schema's required-when rule, so the workbook and the import apply
  the same rule. Always: PLC tag (`device`, `address`) and `status` (Use it?; an empty cell reads as
  `suggested`, which is not mapped). Equipment: with ISA-95 or ISA-88. Site, area and signal: with
  ISA-95. Unit: with ISA-95 or ISA-88. **The ISA-95 unit and the ISA-88 unit are one field, `unit`.**
- **Batch context only when there are batch tags.** With ISA-88 off the `batch_role` column is not read.
  With it on, a role still needs a unit and is unique per unit (rules unchanged).
- **Kyubi Host topic.** `ChannelMapping::path` is `None` without ISA-95. `ChannelMapping::topic` gives the
  ISA-95 path when there is one, else `edge/device/tag`, the tag being the address's own name made
  into a segment (ADR 0006).
- Without ISA-95 on, the path-uniqueness rule does not apply (there is no path); a channel is still
  mapped at most once.

### Tag splitting and pre-fill (built 2026-10-31)

- **Rule-based, no model** (`mapping_prefill.rs` in core, pure). The tag (browse names and the
  address's `s=` part) is split on `/ . _ -` and each piece is read through: ISA-5.1 codes (two to four
  capitals, the first a measured variable, the rest function letters: `LT` level, `TT` temperature, `FT`
  flow, `PT` pressure, ...; `TK201` is a tank, not an instrument), equipment codes (`TK-201`, `P205`
  through ONT-001's class rules), unit and area names, ONT-001 words (`Level`, `Temp`, `Flow`, `Phase`,
  `Batch`), the OPC UA engineering unit, the site's rules, and the confirmed rows (equipment already
  placed in a unit gives its neighbours the same place). Blank when unsure.
- **Precedence:** the site's rules beat everything; an equipment code in the name beats the folder the
  tree suggested; otherwise the tree's suggestion stays and a heuristic fills only what is blank.
- **Guesses are remembered.** The export writes a `guessed` column of `column=value` pairs; a cell is a
  guess (`RawMappingRow::is_guess`) while it still holds the recorded value. The workbook shows guesses
  in lighter text. `status` starts as `suggested` (Not sure); nothing is auto-confirmed.
- **Proposed site rules.** From confirmed rows an engineer corrected (area, process unit, equipment
  class, measures differ from the recorded guess), a word of the tag that at least 5 such rows share,
  with one corrected value and at least four in five of the pre-filled rows containing it, is proposed
  as a rule on the next export (`propose_rules`); rows the export never pre-filled are not looked at.

### Workbook for OT engineers (built 2026-10-31)

Replaces the Equipment and Signals sheets of "Spreadsheet as `.xlsx`" above. CSV is unchanged and stays
supported (it keeps every column, including `guessed` and `not_found`).

- **Sheets, in order:** How to, Tags, Site rules, Allowed words (the last one a person sees), and a
  hidden Technical sheet. Colour and plain text only: no emojis or symbols.
- **Tags: one row per PLC tag.** The PLC tag column is written by the export (the tag's own name, the
  text after `s=`; the whole address if two tags would share a name), grey and locked; the sheet is
  protected without a password and every other cell is unlocked. Engineers never type a tag: on import,
  every row whose PLC tag the export did not write is refused and **all** are reported with their row.
  A tag the PLC no longer lists is kept and marked in **Note** (`not_found`); a browse that stopped at a
  limit marks nothing. Columns after Note are the customer's own and are kept.
- **Layout:** a progress line, then a group bar (WHERE (ISA-95) blue: Area, Process unit, Equipment;
  WHAT (ISA-5.1) green: Instrument tag, Measures, Eng. units, Range min and max; BATCH (ISA-88) purple:
  Batch tag?; DECIDE orange: Use it?), the headers with hover help from the schema, a grey example row,
  then the tags. Only the groups of the standards that are on are shown, plus the cells they require.
  Drop-downs: Measures from ONT-001 (open: a warning), Batch tag? and Use it? (closed).
- **Use it?** is Yes, No or Not sure, stored as `confirmed`, `ignore` and `suggested`. Rows are green,
  grey and yellow; a cell is **red** when Use it? is Yes and a required cell (by the schema's required-when
  rule for the standards on) is empty. Cells the export only guessed are in lighter text until changed.
- **Equipment class** is not a Tags column: it is guessed from the equipment name and the site's rules
  and shown on Allowed words next to each piece of equipment; the Technical sheet keeps it.
- **Site rules:** "a tag that contains" ... "means" equipment class, measures, eng. units, area or
  process unit, "this value", with Use it?. Applied by the next export when Yes. Proposals from the
  engineers' corrections are written as lines marked Not sure; a typed line without an answer counts as
  Yes. A line that says nothing sensible is refused with its row.
- **Allowed words:** each value with a one-line meaning, from ONT-001 and the enums.
- **Technical (hidden), keyed by PLC tag:** `device`, `address` (`nsu=...`), `site`, `uom_ucum`,
  `display_name`, `reason`, `equipment_class`, `guessed`, `not_found` and the file's own `status` and
  numeric `min` and `max`. A row is rebuilt from it on import; a blank Use it? or range cell falls back
  to it. A workbook without the sheet is refused.
- **Demo plant:** `mapping export --demo-plant` writes the workbook for built-in realistic tags (a
  tank TK-201 and pump P-205 in folders with ISA-5.1 tags, a flat-named reactor R-103, flat instruments,
  one batch unit U300, and two tags nobody can name), without a PLC. The same fixture is used by tests.
- Not verified here: how Excel and LibreOffice render it (no spreadsheet program on the build machine);
  the XML is checked by tests.

### Words in data, not in code (built 2026-10-31)

- **ONT-001 carries the matching words.** Each class and property has optional `synonyms` (matched
  whole, ignoring case: `temp`, `running`, `off`; for a class, tag prefixes such as `TK`, `P`), a property
  may have an `isa_letter` (ISA-5.1 first letter), and a `units` table lists `code`, `display` (`degC` and
  `°C`) and the property a unit `measures`. The pre-fill of Measures and Machine type reads only these;
  core has no keyword lists. The loader refuses a synonym used twice in a list and a unit written the
  same as another. `Ontology::builtin` is gone: the shipped file, built into the binary, is the fallback.
- **The workbook shows words, the file keeps codes.** Signal is shown as readable words (`current-phase`
  as `Current Phase`: split at `_ . -`, spaces and case changes, each word capitalised) and read back as
  its segment; Eng. units in the display form and read back as the code (text not in the table is kept as
  typed); Batch tag by `BatchRole::display_name` (`Unit procedure`) and read back as the code. The units
  table is written to the Allowed-words sheet and a workbook is read with the table it carries.

### `mapping import` (M3a step 6, built 2026-10-31)

`kyubi-bin mapping import <file> [--yes] [--into <file>] [--demo-plant]`, workbook or CSV by extension.

- **Only Use it? = Yes (`confirmed`) rows are mapped.** The first line counts Yes, No and Not sure.
  Every Yes row is checked by `check_mapping` (the rules of "Import" above); every problem is printed as
  `Tags sheet, row N (PLC tag <tag>): ...`, with the workbook's own headers in place of column names. Nothing is
  stored unless all Yes rows pass; the exit status is then non-zero.
- **"What changes" before storing.** `diff_mappings` (core, pure) compares the stored mapped rows with
  the file's: added, changed (each cell by its plain header, before and after) and removed. A spelling
  that stores the same (`TK 201`, `0.0`) is not a change; review columns are not part of the meaning.
  Then `Apply these changes? [y/N]`; `--yes` skips it; no answer is a no. A file identical to the stored
  one stores nothing.
- **What is stored.** The whole file as imported, as CSV, in `mapping.csv` next to `channels.toml` (or
  `--into`), written atomically under a lock, so Not sure and No answers are kept and the export keeps
  them. The mapped rows are the `confirmed` ones. The Site rules sheet of a workbook is stored too, as `site-rules.csv` beside the mapping (atomic; the next export applies its Yes lines); it stays in the
  engineers' workbook.
- **Unknown Machine type or Measures** is a warning with the row and PLC tag, and the words are listed as
  proposed new ONT-001 words; the row is still mapped.
- **Needs `[edge] enterprise`** (first part of the path) when ISA-95 is on. `--demo-plant` takes the demo
  tags as the configured channels.
- **History and proposals:** see "Mapping history and ontology proposals" below.
- **Not built yet:** reload of a running edge (decision 5); it needs the pipeline (M4).

### Mapping history and ontology proposals (built 2026-10-31)

- **History (decision 4).** Each `mapping import` that stores a mapping seals one `MappingChange` record
  in the `<edge>/mapping` log (`LogKind::Mapping`, `RecordType::MappingChange` = 5), in `mapping-history/`
  beside the stored mapping. It holds who (OS user, or `--by <name>`), when, the file name, counts
  added, changed and removed, and how the added and changed tags were approved: own row, Equipment
  summary (`reason` = `approved via equipment summary`), or a Yes site rule whose text is in the PLC tag.
  A tag counts once, in that order of precedence. Declined, unchanged and `check` runs record nothing.
  The edge id (`[edge] id` or `--edge`) and the user are needed before anything is stored. If the
  history cannot be written after the mapping was stored, the command fails and says so.
  `kyubi read --mapping-history` shows it (always the folder beside the configuration).
- **Proposals.** Unknown machine types and measures of a stored import are appended to
  `ontology-proposals.jsonl` beside the stored mapping: word, kind, count (tags of the latest import that
  uses it), first seen, up to 3 example PLC tags. A line is added only for a new word or when its count or
  examples change; the file is never rewritten, and `kyubi ontology proposals` shows the last line of
  each word. Nothing changes ONT-001 by itself.

### Bulk approval: Confidence and Equipment summary (built 2026-10-31, schema 1.1)

Hundreds of tags should not need hundreds of clicks. Two aids, both only ways to fill "Use it?":

- **Confidence** (`confidence`, `confidence_reason`; schema 1.1 adds both columns). The export rates each
  new tag: High = area, process unit, equipment, machine type, signal and measures all matched
  known patterns and the PLC gave the units; Medium = one part missing, or no units from the PLC;
  Low = two or more missing, or a spare/diagnostic ("Suggest No"). Pure function `assess` in core. The
  workbook shows it right after "Use it?", locked, the reason as hover text. It is a filter, never a
  decision; changing it does nothing. The How-to explains filter on High, type Yes, Ctrl+D.
- **Equipment summary sheet**: one row per machine (area, unit, equipment). A Yes or No there applies,
  on import, to every signal of the machine that is still Not sure; a signal with its own answer
  keeps it, and a signal suggested as No stays Not sure on a Yes (reported). Approved or declined
  signals record `approved via equipment summary` / `declined via equipment summary` in `reason`.
  The sheet is exported as Not sure everywhere, so it is an action, not state.

### Later: equipment templates and pattern rules ("Ontology evidence" milestone)

Not in M3a. Hundreds of tags repeat the same shape (every tank has level, temperature and a
pump). The "Ontology evidence" milestone adds, on top of the classes and properties above:

- **Equipment templates**: per equipment class, the signals a piece of equipment of that class
  normally has (for example tank: level, temperature, pressure), so the export can offer the
  missing ones and flag the odd ones.
- **Pattern rules**: name patterns that suggest a class or property (`TK-*` is a tank, `*_LT`
  is a level), kept as data next to ONT-001, replacing the hard-coded tag prefixes in core's
  suggestions.

Both only suggest; a person still confirms every row (`status`), and a rule never edits a
sealed record.

### Decisions (2026-11-02)

**Publish column.** A per-row `publish` column (yes or no; default yes for a mapped Yes row; a missing column in an old workbook is read as yes). Setting `publish = no` excludes the point from the Kyubi Host published set; on restart the published-set mechanism clears the vacated retained topic (ADR 0018). The `allow`/`deny` path-prefix filter in `[kokonoe]` config (ADR 0018) stays as a coarser filter that can only narrow the published set further; it does not replace the per-row flag. A point leaving the published set through either mechanism is cleared by the same published-set cleanup.

**Approval basis and note.** Every approval record carries a basis (one of: P&ID, loop check, name and unit match only, vendor document, other) and an optional free-text note. "Verified on site" can be set only by a person and is never set by Kyubi. Evidence shown to the reviewer (name and unit match, observed range and quality) informs the review but is never counted as an approval; it is recorded alongside the approval, never in place of it. See ADR 0002 amendment 9 for the encoding.

**ApprovedBy variants and template.** The `ApprovedBy` kind in `MappingChange` gains two new variants: `bulk_filter` (any filter other than equipment summary was applied to a bulk answer) and `template` (the approval was made via a template reference asset, which is recorded). Together with the basis field, these are encoded in ADR 0002 amendment 9 (one amendment, one KAT vector, additive). Existing `MappingChange` fixtures are unchanged.

**Path conflict.** Two Yes rows that resolve to the same ISA-95 path are a conflict: the import is refused and both rows are named in the error report. The conflict is never auto-resolved by choosing one or the other. Kyubi Host's per-topic collision check at map load (ADR 0018) stays as a second guard.

**Conversions deferred.** v1 sets a unit label only (`uom`, `uom_ucum`). If unit conversions are added later, they apply only at publication (Kyubi Host and the API): publish the raw value and the converted value side by side with the unit label. The sealed log is never altered.

## Open questions

1. **A write endpoint.** Resolved (2026-10-30): the data API never
   writes. Mapping changes go through a separate admin listener, as
   README section 8 now states: disabled by default, on its own port,
   bound to localhost unless configured, every request authenticated. It
   can never modify sealed data, and every change is recorded with who,
   what (before and after) and when. Its authentication scheme gets its
   own ADR when it is built.
2. **Where the mapping history lives.** Proposal: an append-only log per
   edge (`<edge>/mapping`), with the same hash chain, so changes are
   tamper-evident like readings.
3. **Mapping on the cloud side.** The cloud serves several edges (ADR
   0004); its mapping is the union of the edges' mappings, or managed
   there and pushed down. Decide with M7.
4. **Units of measure.** Free text in M3; whether to require UCUM or UNECE
   codes for interoperability.

#### Workbook revision (2026-10-31, supersedes the Layout, colour and Site rules lines above)

- **Columns:** PLC tag, Use it?, Equipment, Machine type, Signal, Measures, Area, Process unit,
  Instrument tag, Eng. units, Range low, Range high, Batch tag?, Note; the first two are frozen.
- **No group bars.** The only strong colours are on Use it? (green Yes, grey No, yellow Not sure) and red
  for a needed cell that is empty. One subtle style marks a guess, by a rule that compares the cell with
  the export's suggestion (kept on the Technical sheet as shown); a changed cell loses it.
- **Top lines:** progress (reviewed, Yes, No; "First check, needs fixing" in red) and site, device, exported at, schema
  version. Header help has an example (Signal: Discharge pressure, Measures: pressure).
- **How to:** red is a first check only; `mapping import` prints the full validation report.
- **Site rules (advanced)** (renamed; the old name is still read) has one worked example line, skipped on
  import; a rule needs an explicit answer, a blank or invalid one is an error.

### Export provenance and stale-base protection (2026-11-02)

Every new export carries the SHA-256 of the stored mapping CSV at capture
(`none` when there is no mapping) and its UTC captured-at time. These are
concurrency metadata, not signatures or authorization. Captured-at is never
inferred from a file's modification time.

- **CSV:** append `base_digest,<digest>,captured_at,<UTC>` to the existing
  `kyubi_mapping_schema,<version>` record. The mapping header and all tag
  columns stay unchanged. Existing Kyubi CSV parsers read the first two
  version cells and ignore the remainder; no comment line, tag row or sidecar
  is introduced. Metadata survives empty exports too. Readers reject partial
  or malformed metadata rather than silently treating it as a legacy file.
- **XLSX:** an additional hidden `Export context` key/value sheet contains
  `base_digest` and `captured_at`. Technical and visible tag columns are
  unchanged. Older workbooks without this sheet remain readable.
- **Export:** retain the captured head throughout browsing and refuse if it
  changes before output. A stale kept draft cannot be stamped with a new base;
  export to a fresh filename without `--keep`, then review/reconcile changes.
  An unprotected kept draft differing from the stored mapping is also refused
  rather than silently granting it current provenance.
- **Commit:** `mapping_commit::commit(expected_base)` owns the destination
  lock, reconciles pending recovery, re-reads the head, and refuses mismatches
  before staging or activating a bundle. Its error says to re-export and lists
  every currently mapped tag the proposed file would remove (explicitly none
  if there are no removals). `mapping check` calls the same read-only guard.
  A first import into an empty store is accepted. Export metadata is removed
  from stored CSV bytes; it is not a meaning column or part of the mapping diff.
- **Legacy:** warn that the Removed list is not protected. For an existing
  store, a changed legacy file needs `--allow-unprotected` or an interactive
  `unprotected` acknowledgement followed by normal confirmation. `--yes` alone
  is insufficient. Read-only check warns but writes nothing. An empty store
  needs no removal override; an unchanged legacy file performs no write.
  Legacy acceptance still passes the previewed current head to commit, so a
  concurrent change after preview is refused.

Both CSV and XLSX tests cover first/current/stale bases, two engineers
(export A, import B, refuse A without changing the head), and legacy warning
and explicit acceptance. A direct commit test covers the shared locked guard.

### Workspace collection revisions (ADR 0020, step 2)

Workspace bundles add credential-free collection intent alongside mapping/rules
under the same atomic current pointer and recovery marker. Mapping export bases
still hash mapping bytes. Workspace audit provenance hashes the framed complete
revision, including collection and rules; legacy audit digests retain their old
meaning. Mapping-only imports preserve existing collection intent. Workspace
startup validates revision integrity, pins one bundle under the import lock, and
loads enabled collection independently of mapping approval. See ADR 0020 for
configuration binding, two-base CAS, restart requirements and CLI preview/apply.
