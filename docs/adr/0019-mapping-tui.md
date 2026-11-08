# ADR 0019: Mapping review TUI

> **Current reading (2026-11-08):** Legacy CSV review retained; connection-first workspace is
> 0020 and unified shell is 0027. Historical screen/key plans and workspace open are read with
> current kyubi open shortcuts.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-11-02
- **Milestone:** Before M6b Parquet. The first slice is the 7-step plan in the
  amendment below; ADR 0017 steps 3 to 5 (rule warnings, workbook columns)
  come after this slice.

## Context

The ISA-95/ISA-88 mapping (ADR 0009) has 5,000+ rows on a real plant.
The review loop today is: export a CSV or workbook, open it in Excel,
answer every row, save, `mapping import`, fix problems, re-export,
restart. That loop is slow and error-prone for one-off changes, spot
checks and SSH sessions. Excel stays as the bulk and offline path.

A terminal UI that uses the same validation, the same `mapping_commit`
transaction and the same history record (who, when, before and after) as
`mapping import` adds no new write path, no new trust boundary and no
new way to reach a PLC. Kyubi never writes to a PLC (ADR 0008, 0011,
0012).

## Decision

### 1. Adapter crate and dependencies

A new crate `kyubi-tui` implements the TUI as an adapter. It depends
on `kyubi-core` only (the domain model) plus `ratatui`, `crossterm`
and `tui-textarea` (terminal I/O). The `portable-pty` (or `expectrl`)
crate is a test-only dependency of the `#[ignore]` pty test (section
10); it is never a runtime dependency. `kyubi-tui` does not depend
on any other adapter crate. `kyubi-bin` composes it with the
concrete adapters, exactly as it does for `mapping import`.

A new core port, `MappingApply` (beside `Check`, `RowReader` and the
log ports), is the TUI's only way to write:

```rust
pub trait MappingApply: Send {
    fn apply(&self, draft: &[u8], rules: Option<&[u8]>, change: MappingChange)
        -> Result<Bundle, MappingApplyError>;
}
```

`kyubi-bin` implements `MappingApply` on top of
`mapping_commit::commit`, the same function `mapping import` calls.
`kyubi-tui` depends on `kyubi-core` only, so it calls
`mapping_commit::commit` through this port and has no other way to
reach the stored mapping; it never links `kyubi-bin` or any other
adapter crate.

### 2. What moves into core, and what stays in each front end

| Layer | What lives there |
|---|---|
| `kyubi-core` (new module `mapping_review`) | `ReviewSession`: the rows, their answers, the pending edits, the check results, the suggestion with reason and confidence. `ReviewFilter`: status, confidence, equipment class, area, text search. `ReviewDiff`: the changes a confirm would apply (reuses `mapping_diff`). `bulk_answer`: apply an answer to every row that matches a filter, recording `approved.equipment_summary` when the filter is by equipment (matching the Equipment summary sheet) or the new `approved.bulk_filter` for any other filter (area, confidence, text search). All pure, no I/O, no async. |
| `kyubi-core::mapping_ontology` (existing) | `check_ontology` (already there). ADR 0017 steps 3 to 5 add rule warnings (missing must-have, present cannot-have), the Check column, the Rule answer column and the Note. These types and the check logic live in core. Both front ends call the same `check_ontology` and the same rule-check function; neither builds its own logic. |
| `kyubi-mapping-xlsx` (existing) | Reads and writes the workbook. Fills the Check, Rule answer and Note columns from the core types. The suggestion reason and confidence text are formatted by core; the xlsx adapter places them in cells. |
| `kyubi-tui` (new) | Terminal rendering, key handling, the draft file, the filter UI. Calls `ReviewSession` for every mutation. Formats the same core types as coloured terminal text instead of spreadsheet cells. |
| `kyubi-bin` (existing) | Composition: loads the mapping and ontology, builds a `ReviewSession`, passes it to `kyubi-tui`. On confirm, calls `mapping_commit::commit` (the same function `mapping import` uses). Records `--by` or the OS user, exactly as `mapping import` does. |

The core `ReviewSession` is the single source of truth for review state.
It is UI-neutral: it knows nothing about ratatui, crossterm, xlsx or
any terminal. Both front ends are thin adapters over it.

**Equipment stays implicit.** There is no separate equipment store. An equipment is the set of mapping rows that share the same equipment name and device; a template is an ONT-001 class with its rule fields. Equipment identity is derived from the mapping rows, never stored independently.

### 3. Ontology rules in both front ends (ADR 0017 steps 3 to 5)

| Artefact | Where | Shared or per front end |
|---|---|---|
| Rule fields on a machine type (`must_have`, `can_have`, `cannot_have`, `parts`) (as ADR 0017, may change) | `mapping_ontology` in core | Shared: one definition, one loader, one inheritance check |
| Rule check: warn on missing must-have, present cannot-have (as ADR 0017, may change) | `mapping_ontology` in core (new function beside `check_ontology`) | Shared: both front ends call it and get `Vec<RuleWarning>` |
| Check column text (the finding) (as ADR 0017, may change) | Core formats it as a plain string | Shared |
| Rule answer (`Fix later`, `Correct as is`, `Wrong machine type`) (as ADR 0017, may change) | Core enum `RuleAnswer` | Shared |
| Note (free text from the engineer) (as ADR 0017, may change) | Core field on the row | Shared |
| Rule exception storage (`Correct as is` with a note) (as ADR 0017, may change) | Core type `RuleException`; `mapping_commit` stores it beside the mapping | Shared |
| Rendering a Check cell in Excel | `kyubi-mapping-xlsx` | xlsx only |
| Rendering a Check line in the TUI | `kyubi-tui` | TUI only |

Neither front end re-implements any check or rule logic.

### 4. Data source

The TUI works on an **exported draft file** only, not a live OPC UA
browse. Reasons:

- The review question is "is this mapping correct?", not "what does the
  PLC have right now?". The draft already holds the browsed tree, the
  suggestions and the confidence.
- A live browse needs an OPC UA session (async, network, credentials).
  The TUI would need the same transport, retry and credential code the
  Source adapter has. That is a second front end for the Source, not the
  mapping.
- The draft file is the contract between export and import (ADR 0009).
  The TUI reads and writes the same file, so `mapping import` can still
  be used on a file the TUI touched, and vice versa.
- SSH sessions may not reach the PLC.

A future "live browse" mode (Later) would add an optional Source session
that refreshes the draft from the PLC tree; the review model stays the
same.

The TUI opens the draft file with a `DestinationLock` (the same
`<name>.lock` sidecar `mapping export` uses). While the TUI holds the
lock, `mapping export` to the same file and a second TUI on the same
file both fail immediately with a clear message. `mapping import` does
not lock the draft (it locks the stored mapping), so importing a
different file while the TUI is open is possible; the TUI detects the
changed stored mapping on confirm and asks what to do (see row 5).

### 5. Screens and keys

All screens fit 80x24. Horizontal scrolling only for wide rows.

| Screen | Content | Keys |
|---|---|---|
| **List** (default) | One row per tag: status icon, confidence, equipment, signal, area/unit, check result if any. Sorted by status then confidence (suggested first, low confidence first). | `j`/`k` or arrows: move; `/`: search; `f`: filter dialog; `y`: Yes; `n`: No; `b`: bulk answer; `Enter`: detail; `t`: tree; `c`: checks; `h`: history; `a`: apply; `q`: quit |
| **Detail** | One tag: every column, the suggestion reason, confidence, check result, rule answer, note. Editable fields highlighted. | `Tab`/`Shift-Tab`: next/prev field; `e`: edit field; `y`/`n`: answer; `Esc`: back to list |
| **Tree preview** | The ISA-95 tree as it would look after all pending Yes answers. Changed branches marked. Equipment that would lose its last signal marked. | `j`/`k`: scroll; `Enter`: jump to that tag in the list; `Esc`: back |
| **Check report** | All check results and rule warnings for the current filter, grouped by kind. | `j`/`k`: scroll; `Enter`: jump to that tag; `Esc`: back |
| **History** | Past imports from the mapping history log, newest first: who, when, added/changed/removed, the file, the transaction id. | `j`/`k`: scroll; `Esc`: back |
| **Filter dialog** | Status (Any / Suggested / Confirmed / No), confidence (Any / High / Medium / Low), equipment class, area, text search. Persisted in the draft. | `Tab`: next field; `Enter`: apply filter; `Esc`: cancel |
| **Confirm dialog** | The diff (added, changed, removed) as `mapping import` would print it. | `y`: confirm and commit; `n`: cancel |
| **Equipment detail** | One piece of equipment: its template (ONT-001 class), each template field with the bound tag and unit (unbound fields shown as gaps), and any extra signals not in the template. Requires ADR 0017 steps 1 and 2 (ontology inheritance and field definitions). Multi-select from the list applies only the values that are the same for every selected tag (equipment, area, unit, publish flag); fields that differ are left unchanged. Binding a template field takes exactly one tag; attempting to assign more than one tag to the same field is an error shown in the status bar. | `j`/`k`: scroll fields; `b`: bind selected tag to a field; `u`: unbind; `Esc`: back to list |

Read-only mode (the stored mapping's lock is held by another process):
all navigation works, but `y`, `n`, `b`, `e` and `a` show "read only"
in the status bar. No draft is written.

### 6. Draft and recovery

| Topic | Decision |
|---|---|
| Format | CSV only in v1: the TUI reads and writes the same CSV `mapping export` writes, so the file is always valid for `mapping import`. xlsx support comes later, through `kyubi-mapping-xlsx`, with an explicit save key so a CSV-only user is never surprised by a format switch. No separate format of the TUI's own. |
| Autosave | Every answer is written to the draft within one second (debounced): CSV only, written to a temp file beside the draft and renamed over it, so a crash mid-write never leaves a half-written draft. At load, the TUI records the draft file's modified time and size. Before each autosave it compares the file on disk against that recorded time and size; if another process changed the file since, the TUI stops autosaving and asks the user (reload, overwrite, or save the pending answers elsewhere) instead of overwriting their change. The draft is outside the stored mapping directory: it is not sealed, not hashed, and a crash loses at most the last second. |
| Crash recovery | On startup the TUI reads the draft as it is. Unsaved answers from the last second are lost; every earlier answer is in the file. The terminal is restored by a panic hook (`std::panic::set_hook`) that calls `crossterm::terminal::disable_raw_mode` and shows the cursor. In raw mode, crossterm delivers Ctrl+C as an ordinary key event, not a signal, so the TUI handles it itself (same as any other quit key) and no `ctrlc` crate or signal handler is needed. |
| Stored mapping changed | On confirm, the TUI reads the stored mapping's head (latest bundle digest). If it differs from the one the draft was exported against, apply with that stale base must be refused, not merged blindly: the TUI shows the diff between the two stored versions and offers only (R)ebase the draft onto the new mapping or (A)bort and re-export. Rebase keeps the draft's answers for every tag the other change left unchanged, and re-runs suggestions and checks only for the tags that change touched. There is no "apply anyway": a stale base can carry an answer for a tag the other change already resolved differently, and applying it would silently overwrite that resolution. |

**Implemented 2026-11-02:** the guard is in `mapping_commit::commit`,
which owns the lock and requires the expected base for both front ends.
`mapping import` checks the exported base during preview, releases its preview
lock, then commit rechecks under its own lock; a change in that interval is
refused. The TUI passes the export-time base, not the head when an old draft
happens to be opened. See ADR 0009 "Export provenance and stale-base protection".

### 7. Apply (confirm flow)

1. The TUI builds the diff (`mapping_diff::diff_mappings`) between the
   stored mapping and the draft's Yes rows.
2. It shows the Confirm dialog (the diff, as `mapping import` prints it).
3. On `y`, it applies through the `MappingApply` port, with the same
   arguments `mapping import` would pass to `mapping_commit::commit`:
   the full file bytes, the edge, and a
   `MappingChange` whose `by` is `--by` or the OS user, `at` is now,
   `file` is the draft's name, and the counts are from the diff. The
   `approved` field records how each Yes was approved (row, bulk, site
   rule), exactly as `mapping import` does.
4. On success, the TUI shows "Stored. N tags mapped." and stays open on
   the updated list (the draft is now the stored mapping).
5. On failure (a check fails, the stored mapping changed, I/O error),
   the TUI shows the error and returns to the list. Nothing is stored.

The TUI never writes to the stored mapping except through the
`MappingApply` port. There is no second write path.

### 8. Excel coexistence

| Scenario | Behaviour |
|---|---|
| Export, review in the TUI, apply | Normal flow. The draft is the exported file. |
| Export, review partly in Excel, open in the TUI | The TUI reads the file as it is, including the Excel answers. It continues from there. |
| Export, open in the TUI, also open in Excel | The TUI holds the lock. Excel can open the file (read), but `mapping export` to the same file fails (the lock). The TUI compares the draft's modified time and size before each autosave (section 6); if Excel saves over the file while the TUI is open, the TUI's next autosave sees the change, stops, and asks the user instead of overwriting Excel's save. To avoid the interruption: close the TUI, edit in Excel, then reopen or import. |
| Two TUIs on the same draft | The second one fails to take the lock and exits with an error. |
| TUI open, `mapping import` of a different file | Allowed: `mapping import` locks the stored mapping, not the draft. On the next confirm the TUI detects the changed stored mapping (row 6). |

The TUI and Excel are interchangeable front ends over the same draft
format and the same commit path. They can be mixed on one mapping, but
not at the same time on the same file.

### 9. Terminal requirements

- 80x24 minimum. No mouse (Later). Keyboard only.
- Works over SSH (no local display needed).
- Honors `NO_COLOR` (no ANSI colour when set).
- Restores the terminal on panic: the panic hook calls
  `disable_raw_mode` and `execute!(Show)`. Ctrl+C needs no handler of
  its own: raw mode delivers it as a key event the TUI reads like any
  other key, so it always exits through the same cleanup path.
- No tokio in the TUI crate. The TUI is synchronous: `kyubi-bin`
  runs it on a plain thread (not the async runtime), parallel to any
  Source pipeline. `mapping_commit::commit` is itself synchronous
  (blocking file I/O, no `.await`), so the `MappingApply` port is a
  plain synchronous call: no bridging is needed between the TUI thread
  and the commit call. If a future live-browse mode (section 11) needs
  async, it spawns a runtime in a background thread of its own.

### 10. Tests

| Kind | Where | What |
|---|---|---|
| `ReviewSession` unit tests | `kyubi-core` | Filter, bulk answer, diff. Pure, no I/O. |
| `ReviewSession` rebase tests (step 7) | `kyubi-core` | Rebase onto a changed stored mapping: unchanged tags keep their answer, changed tags get suggestions and checks re-run. Pure, no I/O. |
| `ReviewSession` + ontology rule checks | `kyubi-core` | Rule warnings appear, a `Correct as is` answer stores an exception, the check column text matches. |
| ratatui `TestBackend` snapshot tests | `kyubi-tui` | Each screen renders at 80x24 from a known `ReviewSession`. Snapshots are committed so a rendering change is visible in the diff. |
| One `#[ignore]` pty test | `kyubi-tui/tests/` | Spawns the TUI in a real pty (`portable-pty` or `expectrl`), sends keystrokes, asserts the draft file after quit. Ignored in the gate because it needs a real terminal. The user runs it manually. |
| Commit through `mapping_commit` | `kyubi-bin/tests/` | The same integration test `mapping import` has, but called from the TUI's confirm path. |

### 11. Later

| Topic | Notes |
|---|---|
| xlsx support | `kyubi-tui` reads and writes xlsx too, through `kyubi-mapping-xlsx`, behind an explicit save key so switching format is a deliberate choice, not a default. |
| Mouse support | ratatui supports it; add once keyboard-only is complete and tested. |
| Template definition | Defining a new ONT-001 class (template) in the TUI writes an ontology proposal to `ontology-proposals.jsonl` (same as an unknown class on import). A site overlay file that extends or overrides the shipped ONT-001 without editing it is an open decision. |
| Live OPC UA browse | An optional Source session refreshes the draft from the PLC tree. The review model stays the same; the data source changes. |
| Web version | The core `ReviewSession` is UI-neutral. A web front end (a SPA or a KairOS page) would be another adapter over it, served by `kyubi-api`. |
| KairOS reuse | The KairOS Design page (ADR 0009, Later) maps tags through the API. It would call the same `ReviewSession` methods through a JSON-over-HTTP adapter, with the same validation and the same commit path. |

## Consequences

- One review model in core; two front ends (TUI and xlsx) are thin
  adapters. A third (web) adds no new logic.
- No new write path: the TUI commits through `mapping_commit`, exactly
  as `mapping import` does.
- No new trust boundary: the TUI reads a local draft file and writes to
  the local stored mapping. It never touches a PLC or a network service.
- Ontology rule logic (ADR 0017 steps 3 to 5) is in core once; both
  front ends render its output.
- The draft file is the same format `mapping export` writes. The TUI and
  Excel are interchangeable.
- A future live-browse mode or web front end reuses the core model
  without changing it.

## Alternatives considered

- **Web-only (KairOS page).** Needs the API milestone (M3b) and a
  browser. SSH sessions and offline plants have neither.
- **TUI with its own validation.** Duplicates the checks and the commit
  path. A bug in one front end would not be a bug in the other; the
  mapping would depend on which tool was used.
- **TUI with live OPC UA browse.** Doubles the transport code and needs
  credentials and network from the terminal. Later, not now.
- **A separate draft format (JSON, SQLite).** One more format to support
  and convert. The CSV/xlsx file is already the contract.

## Amendment: mapping workspace (2026-11-02)

Where this amendment differs from the text above, this amendment wins.

### Design

The TUI is a mapping workspace, not a tag list. It opens a captured
export (a draft file, never a live reading) and shows it as equipment
with their fields and source tags.

**Header.** Kyubi, the draft name, "captured \<date\>" (the date the
draft was exported) and "N unsaved changes".

**Tabs.** Equipment, Sources, Review changes.

**Equipment tab.** Choose or create equipment (name, class, location
mapped to site, area, process unit). The class supplies its fields. An
unbound field means "no mapping", never "sensor missing". Equipment, its
fields and the source tags are visible together.

**Field mapping.** Actions are named "Choose source" and "Change unit",
not "Enter to edit". Choosing a source shows the proposed connection
(source tag, equipment and field, source unit read-only, UoM) with
Confirm and Cancel.

**Bulk operations.** Filter, select rows or all filtered, then Assign
equipment, Assign location, Ignore, Approve. Before applying: a preview
with counts of new assignments and conflicts, with Apply, Review
conflicts, Cancel. Binding sources to fields previews each match and
never binds everything to one field. Units apply only where compatible;
exceptions are listed.

**Patterns.** Explicit, name-based patterns like `{equipment}.LT` to
`{equipment}` / Level. No ML. Previewed per equipment as Ready, Conflict
or Missing; only reviewed matches are applied. Patterns are not stored in
v1. They replace the asset template idea of the earlier amendment for v1.

**Findings.** Shown beside the equipment or connection with a next
action. Approval is the engineer's decision. Physical verification is
separate and never set by Kyubi.

**Review changes tab.** Changes grouped by equipment, with unresolved
findings. Save reviewed changes through `MappingApply`, recording the
reviewer, time, changed fields and approval decisions. Undo of staged
changes before saving. A stale stored version is refused (the existing
stale-base rule, section 6, which becomes a prerequisite for save).

**Excel stays interchangeable.** Same definitions, same validation, same
commit path. An export key goes through a port implemented by
`kyubi-bin` with the xlsx adapter.

### Decisions

1. **Equipment stays implicit.** An equipment with no bound tag lives in
   the session only and is not saved; the UI says so.
2. **Location maps to site, area, process unit.** No new hierarchy.
3. **Fields, requirements and prohibitions are class-level only** and
   need ADR 0017 steps 1 and 2 first. Scope: "class".
4. **Conversions deferred.** Source unit read-only from metadata, one
   editable UoM.
5. **Coverage in the first slice is mapped and unmapped only.** "Not
   installed", "not applicable" and "unknown" need a new record
   (equipment, field, state, note, who) and are a later step.
6. **Evidence links** are a reference in the note text. No attachments.
7. **The export records the captured-at time and the base digest**
   (shared with the stale-base guard, critical item 2, which becomes a
   prerequisite for save).
8. **Edit operations are pure core** with an undo log in
   `ReviewSession`.
9. **First slice uses the existing `ApprovedBy` row category.** Basis,
   `bulk_filter` and template encodings (ADR 0002 amendment 9) are a
   later step.
10. **The header says Kyubi**, not Kyubi Host.

### First slice

Create TK201, bind Level, check, save, reopen, export to Excel.
Everything else comes after.

### Plan (replaces the step list above)

Steps already built (core `mapping_review`, the list and detail screens,
theme work) are reused where they fit the workspace model or replaced
where they do not.

| Step | Deliverable | Depends on | Model |
|---|---|---|---|
| 1 | ADR 0017 steps 1 and 2: rule fields, schema, seed rules, inheritance | -- | Sonnet then Opus |
| 2 | Core workspace model with edit log and coverage | Step 1 | Opus |
| 3 | Stale-base guard with captured-at | 1 (can-run-early; independent of 2) | Opus |
| 4 | TUI shell with theme, bars, tabs and the Equipment screen | Step 2 | Sonnet |
| 5 | Choose source flow and Confirm connection | Step 4 | Sonnet |
| 6 | Review changes, save, autosave and reopen | Step 5 | Opus |
| 7 | Excel export key | Step 6 | Sonnet |

After the slice: bulk assignment with previews, patterns, coverage view,
findings in context, change impact, then the later amendment items
(section 11).

### Reconciliation notes (2026-11-02)

**Section 5 mapping to the amendment.**
The amendment replaces section 5's screen list:

| Section 5 name | Amendment equivalent |
|---|---|
| List screen | Sources tab |
| Equipment detail screen | Equipment tab |
| Detail screen | Proposed-connection panel (Choose source → Confirm/Cancel) |
| Filter dialog status field | Yes / No / Not sure |

Filter statuses use the workbook display words: **Yes** (confirmed), **No** (ignore),
**Not sure** (suggested). The labels "Suggested" and "Confirmed" are not used in the UI.

**What is reused and what is replaced.**
Reused unchanged: the core `mapping_review` module (`ReviewSession`, `ReviewFilter`,
`bulk_answer`, `mapping_diff`); the TUI theme, Unicode-safe text truncation and the bars
widget already committed to `kyubi-tui`. Replaced: the list screen and detail screen
layouts; the tab-and-panel arrangement from the amendment starts from scratch.

**"Unsaved changes."**
The header "N unsaved changes" counts answers recorded in the draft (autosaved within one
second) but not yet applied to the stored mapping through `MappingApply`. Undo is
session-only (held in the `ReviewSession` edit log) and is lost on quit; it does not roll
back the draft file.

**"Ignore" in bulk operations.**
The bulk action "Ignore" sets the workbook answer **No** (`MappingStatus::Ignore`). It is
not a new state. The label "Ignore" is a synonym for No in the bulk-action context; the
stored value and the workbook display are both "No".

**Approval in the first slice.**
Decision 9 applies: the first slice uses the existing `ApprovedBy` row category. It
carries no basis field and no note (ADR 0002 amendment 9 is a later step). The line
between an engineer's approval and physical field verification is stated in UI text only;
Kyubi never sets a "verified" flag.

**Open question: single-valued fields.**
A field (e.g. `temperature`) is single-valued per equipment in the current model: one tag
bound to one field. Equipment that has two measurements of the same kind — product
temperature and jacket temperature on a vessel — needs a disambiguation rule: a suffix, a
role label, or a sequence number. This is not decided. The OT engineer must be consulted
before step 2.

**Step 1 scope.**
Seed rules in step 1 cover **tank** and **vessel** only. Rules for other classes (reactor,
pump, agitator, valve, …) require OT engineer review before they are added to ONT-001.
The entries in `ont-001.json` are marked with a comment as a draft awaiting review.

## Thin slice landed (step 0, 2026-11-02)

`kyubi mapping review <draft.csv> [--by NAME]` is wired end-to-end:

- **`kyubi-core`** — `MappingApplyError`, `MappingApply` port, `DraftSave` port.
- **`kyubi-bin/src/mapping_review.rs`** — `BinMappingApply` (validates and passes the
  expected base to the locked `mapping_commit::commit`) and `BinDraftSave` (CSV
  serialiser). Unit tests cover first-import success and stale-base refusal.
- **`kyubi-tui`** — `DraftContext` injected via `run_with_context`; `'a'` builds diff
  text and opens `Screen::Confirm`; `'y'` on confirm calls `do_apply()`; `'s'` calls
  `save_draft()` (mtime/size guard, atomic rename). Key tests and confirm-dialog snapshot
  added.

The temporary `BinMappingApply` guard has been removed. It validates and
passes the draft's expected base through to the shared locked commit.
`BinDraftSave` preserves the captured-at time and base in CSV's schema-version
record. A legacy draft warns at open and needs `mapping review
--allow-unprotected` when a stored mapping exists; missing provenance is not
replaced silently with a protected export. The legacy open-time head is still
passed to commit to protect changes made during that review session.
Stale refusals include the tags that would be lost. Re-export and review again;
there is no force flag that bypasses a known stale digest.

### Presentation consistency (2026-11-02)

This polish keeps the existing review, save and apply paths and the detail
form layout. The only added shortcut is the requested contextual `?` help
overlay (Esc or ? closes it); `?` remains text in an active detail edit.
The table, filter and detail use one adapter label mapping from core status:
Yes / No / Not sure. Core provides whole-session counts and observational
edited-row counts, including direct field edits, without altering decisions.
Edited markers mean answered or changed during this session, not a new
approval category. Saving changes the footer's saved indicator, not these
session counts.

The list shows device:address, Process unit and UoM consistently; Class, Site
and UoM columns appear at 160 columns. Content-based capped widths use
unicode-width, two-space gutters and ellipses; rows never wrap. The existing
inspector and responsive viewport remain. One Theme owns ANSI-16 colours,
status/locale fallbacks and non-colour emphasis. NO_COLOR suppresses colours;
non-UTF-8 locales additionally use ASCII decorations and status icons.
Committed TestBackend text-and-style snapshots cover list, filter and help at
80x24 and 160x50, plus a NO_COLOR list. `cargo run -p kyubi-tui --example
review -- --dump` prints plain-text examples of all existing screens and help;
these are generated tags, not live data.

### Review serialization and apply consistency

Review answers are materialized into the canonical status column before serialization. A single session snapshot supplies the existing CSV writer, mapped-row count, diff and import-compatible approval counts. Apply stores those exact canonical bytes; save preserves the same answers and export provenance. Individual Yes answers count as row approvals; equipment-summary and bulk categories retain their existing meaning. Confirmation states how many rows would be mapped; zero Yes rows are refused with “Nothing to apply”.

### Connection workspace follow-up (ADR 0020)

The CSV review screen remains the legacy file workflow. ADR 0020 defines the
connection-first workspace, independent collection intent and explicit bulk
selection. Steps 1–2 provide the tested core foundation and durable combined revision/runtime
path. Direct browse, TUI bulk keys and template/Excel collection interchange remain
subsequent review milestones. The existing CSV screen has no new keys.

### Workspace terminal entry point (ADR 0020 step 3)

`workspace open` now browses configured connections directly and uses the core
workspace for explicit bulk selection, independent collection and mapping answers,
retained drafts, whole-revision preview and recoverable apply. The existing
`mapping review draft.csv` remains the legacy CSV-only screen. Its keys and
committed snapshots are unchanged. See ADR 0020 for bindings and limitations.
