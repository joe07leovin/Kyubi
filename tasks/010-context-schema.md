# 010 — Context engine: schema as data (ISA-95 becomes one pack)
Status: STUCK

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
Commit: this task-only blocker record; previous implementation is tag task-010-context-schema, reviewed REDO below.
Changed: no implementation edits in r1; checkout verified main at 945b2ca with the private Kyubi origin.
Evidence: mapping_suggest.rs:95,98 contains the prefill dictionary literal ["area", "zone", "hall", "building"].
Blocked: Review #4 requires an empty expanded vocabulary scan, while Brief Don't and Review #5 leave naming words for 2a3a2.
Decision needed: exempt unchanged naming dictionary literals until 2a3a2, or expand this task to extract naming dictionaries into injected packs without changing outputs.
Remaining: all five r1 review fixes; no legacy API removal or new completion claim has been made.
Checks: read-only source inspection only this pass; previous implementation checks are historical, not r1 evidence.
Safety: source, fixtures, user data/WALs, credentials and tools/local-demo.ps1 unchanged.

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
