# 011 — Context: naming as data (words, letters, tables leave the code)
Status: DONE

## Brief
Goal: WANT.md Next #2a3a2. The pre-fill, suggester and confidence code hold no vocabulary; every
word, letter and table comes from naming packs. Shipped packs give identical guesses.
Change:
1. Capture first, before any edit: run today's pre-fill over the demo plant plus a messy tag list
   (Cyrillic/umlaut names, ISA-5.1 tags, batch words, spares, folders) and store every guessed
   cell, confidence and reason in `testdata/context-011/` as the golden.
2. Naming packs in `context/naming/*.toml`, discovered from the folder like schema packs, loaded
   and injected by kyubi-bin (no pack name in code). A pack declares the schema fields it can
   fill and, per field, its data: word lists, patterns, letter sets, transliteration table.
3. Move into packs and delete from kyubi-context: `ISA_FUNCTION_LETTERS`, the folder `GROUPS`,
   the batch-role and ignore-reason words, the unit/area tests in `looks_like_unit/area`, the
   `transliterate` table, the fixed guess keys (`"area"`, `"unit"`, ...) and reason wording.
4. `RuleMeans::Area/ProcessUnit` and the fixed `TagGuess` fields become pack-named fields: a site
   rule targets any field a naming pack declares; the Site rules sheet lists kinds from the packs.
5. Carried from 010: `TemplateField.batch_role` becomes a neutral role value (stored key too) and
   `RawMappingRow.instrument_tag` becomes a pack-named cell.
6. No naming pack: nothing is guessed, every row is "unsure" with a neutral reason, no error.
   One shared naming-pack contract test; a company naming pack in a temp dir changes guesses
   with zero code edits.
Don't: the ontology/dictionary (ont-001, incl. its `isa_letter` data), generator or score (2a3a3),
editions/lock (2a3a4), schema-pack format, TUI layout. Sealed log untouched. No partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-core -p kyubi-context -p kyubi-config -p kyubi-mqtt -p kyubi-bin
  -p kyubi-mapping-csv -p kyubi-mapping-xlsx -p kyubi-tui`
- Golden: with the shipped packs the step-1 capture and `testdata/context-010` are byte-identical
- Tests: no naming pack = all unsure, no error; company naming pack works with zero code edits
- The 010 vocabulary grep (same pattern, plus `isa.?5`), now with no exempt files, is empty over
  the src of kyubi-core, -context, -bin, -mqtt, -tui, -mapping-csv, -mapping-xlsx (tests and
  Ratatui geometry excepted; report geometry count as in 010). No word-list gate beyond that:
  the no-pack and company-pack tests are the proof that no naming word is left in code
- `cargo test -p kyubi-core --test adapter_agnostic` passes

## Result
Commit: tag task-011-context-naming on this commit (main; base 50aa698).
Changed: explicit bounded naming selection/immutable packs; arbitrary cells/rule kinds, field-specific character/letter overrides, consistent pack precedence; shared file discovery reused.
Changed: template role/value and stored key neutral (store revision 2); instrument tag is a named cell; absent naming/assessment criteria stay uncertain; inactive rules retained unbound.
Capture: all 34 pre-edit cases unchanged (original input/golden SHA-256 values verified); new JSON fixtures protected from checkout EOL conversion.
Check output: cargo fmt --check + explicit changed-bin rustfmt PASS; cargo clippy --workspace --all-targets -- -D warnings PASS.
Check output: exact eight-crate suite PASS (948 passed, 0 failed, 2 ignored/not run); adapter_agnostic PASS (1); native CLI company/no-naming export and both golden sets/old WAL PASS.
Vocabulary: 0 production matches across all seven src roots, including the three naming modules; no whole-file exemptions (test items excluded).
Geometry: 183 matching lines in kyubi-tui/src/{bulk_render,business_catalog,connection_setup,help,inspect,operate,presentation,render,run,settings_screen,shell,workspace_inspector,workspace_render}.rs, reviewed as Ratatui Rect/frame.area().
Gate maintenance: two stale TUI fixture expectations aligned with unchanged rendering; terminal snapshot padding retained. Schema-pack format, dictionary behavior/data and sealed log unchanged.
Safety/limits: owner WANT/ADR/rules edits, tools/local-demo.ps1, data, WALs and credentials untouched; old template store revisions refused without migration; other platforms/live I/O not exercised.

## Review
Brief amended (2026-11-11), resume from the working tree: the `batch|phase|spare` grep was a
brief error and is removed from Check. Transport batching, operation phases and existing
schema-pack keys (`batch_at`) are structure, not naming; leave them. Still required: no naming
word, letter or table as a literal in mapping_prefill.rs, mapping_suggest.rs or
mapping_confidence.rs; the reviewer reads those three files. Keep the captured golden as is.

Review r1 (2026-11-11): Verdict: DONE. Checked 3876b20 here: fmt, clippy --workspace and the
eight-crate suite pass (948 passed, 0 failed, 2 ignored); adapter_agnostic passes. golden.json
has the SHA-256 recorded before any production edit, and testdata/context-010 is unchanged.
mapping_prefill, mapping_suggest and mapping_confidence hold no word, letter or table; all of it
is in context/naming/industrial.toml, selected by config (no pack name in code). No-pack and
company-pack tests pass in kyubi-context and through the native CLI. Both 010 leftovers and the
stale Operate snapshot from 009 are fixed. Note: equipment template stores of revision 1 are
refused (dev phase, no migration).
