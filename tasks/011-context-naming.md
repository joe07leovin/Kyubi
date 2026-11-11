# 011 — Context: naming as data (words, letters, tables leave the code)
Status: BRIEF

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
- The 010 vocabulary grep, now with no exempt files and adding `batch|phase|spare|isa.?5`, is
  empty over the src of kyubi-core, -context, -bin, -mqtt, -tui, -mapping-csv, -mapping-xlsx
  (tests and Ratatui geometry excepted; report geometry count as in 010)
- `cargo test -p kyubi-core --test adapter_agnostic` passes

## Result

## Review
