# 010 — Context engine: schema as data (ISA-95 becomes one pack)
Status: DONE

## Brief
Goal: WANT.md Next #2a3a. Core knows no standard. Hierarchy, roles, columns and topics come from
schema packs (data). ISA-95 is one pack; a company schema is another file with zero engine edits.
Change:
1. kyubi-core keeps only neutral types: `Path` (ordered level id + segment), declared role names,
   `ContextEditionId`, and a `ContextResolver` trait. `Isa95Path`, `Isa95Segment`, the `Standard`
   enum and `BatchRole` leave core.
2. New crate `kyubi-context`: the mapping_* modules move here from core; a `SchemaPack` loader and
   one shared pack contract test. Packs in `context/schema/*.toml`, discovered from the folder:
   levels, segment rules, roles, optional `aligns` to another pack, topic template, `batch runs at`.
   Ship isa95, isa88, isa51 and an isa95+isa88 hybrid.
3. Mapping columns, import checks and the workbook read the active pack(s), not fixed columns.
4. Egress mapping rows (`run_kokonoe::mapping_rows`) and Kokonoe MQTT/Sparkplug topics come from the
   pack's levels and topic template; nothing in kyubi-bin or kyubi-mqtt names a level.
5. No pack configured: a tag's path is its raw address; mapping, egress and status keep working.
6. kyubi-bin is the composition root: it loads packs and injects them. No pack name in code.
Don't: naming words/letters (2a3a2), generator or score (2a3a3), editions/lock/definitions log
(2a3a4), rules engine, web/TUI redesign. Sealed log format and seal order untouched. No partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-core -p kyubi-context -p kyubi-config -p kyubi-mqtt -p kyubi-bin
  -p kyubi-mapping-csv -p kyubi-mapping-xlsx`
- Golden tests: with the isa95 pack, topics, Sparkplug births, workbook and mapping CSV are
  byte-identical to fixtures captured from main before the change; an existing WAL still reads
- A company pack (plant/building/line/cell/station) in a temp dir works end to end with zero code
  edits; no pack = raw-address paths, no error
- `git grep -n -i -E "isa.?95|isa.?88|enterprise|\bsite\b|\barea\b" -- crates/kyubi-core/src
  crates/kyubi-bin/src crates/kyubi-mqtt/src` empty (packs and tests excepted)
- `cargo test -p kyubi-core --test adapter_agnostic` passes

## Result
Commit: tag task-010-context-schema-r2 on this commit (main; base f2761ac).
Changed: removed legacy types/fixed hierarchy cells; packs inject fields, validation, paths, roles and presentation through all consumers.
Changed: unknown columns retained; identity edits refused; no-pack guesses suppressed; short diagnostics separate from sheet titles; responsive review columns compose by field.
Check output: cargo fmt --check + explicit changed-bin rustfmt PASS; cargo clippy --workspace --all-targets -- -D warnings PASS.
Check output: Brief seven-package suite PASS (830 passed, 2 ignored/not run); affected TUI suites PASS (65); adapter_agnostic PASS (1).
Evidence: unchanged CSV/workbook/topic/Sparkplug byte goldens; old sealed WAL reopened; native CLI company/no-pack workflow; pack composition and no-pack guess tests PASS.
Vocabulary: 0 production schema matches; only mapping_prefill.rs/mapping_suggest.rs/mapping_confidence.rs exempt; legacy types and fixed row hierarchy/role fields absent there too.
Geometry: 183 matching lines in kyubi-tui/src/{bulk_render,business_catalog,connection_setup,help,inspect,operate,presentation,render,run,settings_screen,shell,workspace_inspector,workspace_render}.rs (Ratatui Rect/frame.area(), reviewed separately).
Safety/limits: data, WALs, credentials and tools/local-demo.ps1 untouched; owner's existing rules.md edit retained unstaged; other platforms/live systems not exercised.

## Review
Verdict: REDO (r1). Checks pass here: fmt, clippy, 853 tests, goldens, grep. Production check,
columns and egress are pack-driven. But the ISA engine was moved, not removed (rules.md #10):
1. kyubi-context still holds vocabulary in code: `Standard` enum, `Standards`, `Group::standard`,
   `Isa95Path`/`Isa95Segment`, `BatchRole`, `col::SITE/AREA/UNIT`, the old `check_mapping`. Delete
   them; tests use packs. Levels and roles come only from the injected `Engine`.
2. `RawMappingRow` has fixed `site/area/unit/batch_role` fields. Path and role cells become
   pack-named cells; every reader (prefill, review filter, equipment, workspace kinds, xlsx summary,
   TUI labels "Site"/"Area") takes names and headers from the pack.
3. `MappingSchema::current()` compiles `mapping-format.toml` (ISA columns) into the engine and prod
   code calls it. Remove it; the composition root injects the schema. No pack = neutral columns only.
4. Widen the vocabulary grep to kyubi-context, kyubi-tui, kyubi-mapping-csv/xlsx src; must be empty.
5. Keep goldens byte-identical and all Check lines passing. Prefill words stay as is (2a3a2).

Owner clarification (2026-11-11): skip only mapping_prefill.rs, mapping_suggest.rs and
mapping_confidence.rs in the expanded vocabulary scan. These files may retain naming
dictionaries and guess logic, but not legacy types or fixed row hierarchy/role fields.
Every other production reader takes cells and labels from the injected schema. ISA-pack
suggestions remain byte-identical; an empty pack set produces no guesses. Naming-pack
extraction remains 2a3a2, outside this task.
Owner clarification: retain Ratatui Rect geometry variables and frame.area() calls;
report geometry matches separately in Result (count and files). Row/filter cells,
draft fields and operator headers remain schema vocabulary and must be absent.

Owner decision (r2, 2026-11-11): REDO, resume from the working tree.
1. Give the pack a separate short diagnostic label for a sheet (e.g. `Site rules`); errors use it,
   the sheet title stays `Site rules (advanced)`. Keep the assertion at workbook.rs:653 as is.
2. Then run every pending gate in your Result and deliver one commit.
3. rules.md #6 is loosened: stop only when you have no new fix to try.

Review r2 (2026-11-11): Verdict: DONE. Checked 616964d here: fmt, clippy --workspace and the
seven-package suite pass (830 passed, 0 failed, 2 ignored); goldens in testdata/context-010 are
untouched since r1; the company-pack and no-pack tests pass. Legacy types, fixed hierarchy/role
row fields and `MappingSchema::current()` are gone; every vocabulary match left is a test, one of
the three exempt files, or Ratatui geometry. TUI labels now come from pack headers (snapshots
changed accordingly). Carried forward, not blocking:
1. `TemplateField.batch_role` and `RawMappingRow.instrument_tag` are still fixed names; fold into 2a3a2.
2. `cargo test -p kyubi-tui --test operate` fails on a stale broker label in a snapshot; it dates
   from task 009 (fixture changed, snapshot not), outside this task's Check.
