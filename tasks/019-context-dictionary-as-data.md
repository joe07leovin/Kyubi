# 019 — Context: the dictionary as data, and the sort of a signal
Status: REDO

## Brief
Goal: WANT 2a3a3b, whole item. What a kind of machine is and has stops being one built-in file
and becomes packs, written as plain sentences; a setpoint is told apart from a reading.
Change:
1. Dictionary packs are data files in context/dictionary, selected in config like schema and
   naming packs. ontology/ont-001.json becomes the shipped sample pack; the loader in kyubi-bin
   and the types in kyubi-context read packs, not that file. No pack: no hints, no error.
2. One sentence grammar, every word from a table in the pack (so another language is another
   table): `<kind> <verb> <what> [if it has <part or measure>]`, `<kind> is a <kind>`,
   `<kind> has part <kind>`. Verbs: must have / usually has / can have / must not have.
   What: a measure, optionally with its sort, or `one of` several. Today's must_have,
   can_have, cannot_have and parts fields are rewritten as such sentences.
3. Packs layer (shipped, then a company's). A child adds and never contradicts; a pack that
   contradicts is refused, naming both sentences and their files.
4. Sort is its own schema field beside the measure (reading, setpoint, state, alarm; the list
   is the pack's). Schema packs declare the column; the words that reveal it (SP, SV, PV, CMD,
   ALM ...) come from naming packs, per style. `TK201_LVL_SP` gives measure level, sort
   setpoint; a name with no such word leaves sort unsure, never guessed.
5. ContextResolver (kyubi-core, neutral types only) answers: what a kind is expected to have,
   and a point's kind, measure and sort each with sure / unsure. Mapping checks use it; rules
   will. A caller cannot get a sort for a point whose sort is unsure.
6. Bench: world and style files state the sort truth, independent of every pack; score.toml
   scores sort on its own (right / wrong / unsure); baseline and gap list regenerated; the
   study / unseen split and its rules stay. The 013 draft dictionary becomes a DRAFT pack.
7. Carried from 018: the version refusal says its range in plain words, not Rust notation.
Reuse (rules.md 11): the pack loading in pack_files.rs and naming_pack.rs; the existing checks
in mapping_ontology.rs; no second loader, parser family or checker.
Don't: any kind, verb, sort word or letter in shared code (rules.md 10); learned models; the
edition lock or signing (2a3a4); names from files (2a3a3c); rules engine; adapters; tasks/lanes.
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test -p kyubi-context -p kyubi-context-bench -p kyubi-core -p kyubi-bin
  -p kyubi-mapping-xlsx -p kyubi-mapping-csv -p kyubi-mqtt`, including: the sample pack gives the
  same mapping warnings as ont-001.json did; a contradicting child is refused; an empty pack
  set works; a second-language verb table parses the same sentences; unsure sort is unsure
- With the shipped packs, every existing column keeps its values (goldens differ only by the
  new sort column); study and unseen right / wrong for the existing fields do not get worse
- Bench prints sort right / wrong / unsure for shipped, draft and empty; empty has 0 right
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- Tutorial (rules.md 12): docs/tutorials/019-dictionary.md — add one sentence to a company pack,
  see the new hint; add a contradicting one, see it refused; see a setpoint told from a reading

## Result
Commit: `task-019-dictionary-packs` (this task's commit).
Changed: selected, bounded TOML dictionary packs use pack_files discovery; sample and DRAFT packs replace runtime JSON projections; no selection means no hints and selected errors never fall back. Removed the obsolete JSON-schema dependency; the old JSON remains a legacy test capture only.
Changed: one data-word sentence grammar compiles inheritance, parts, required/usual/allowed/forbidden expectations, sorted quantities, alternatives and conditions; additive layers reject contradictions/cycles with both statements and file origins.
Changed: neutral ContextResolver expectations and independent sure/unsure kind/measure/sort; mapping checks respect company column bindings and confirmed sort. Schema/naming data adds signal_sort without a default guess. Peer-version refusal ranges now use plain words.
Bench: regenerated baseline/gaps; study sort shipped/draft 1013 right / 6 wrong / 89 unsure; held-out sort 77 / 78 / 319; empty 0 right in both roles. Every pre-existing field/profile/role retains or improves right and does not increase wrong versus 3d3f9ad; held-out evidence remains count-only.
Check output: pinned Windows preflight; fmt --check PASS; workspace all-targets Clippy -D warnings PASS, plus final affected context/xlsx/mqtt and CLI-test Clippy PASS. CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2, explicit Python313, KYUBI_SKIP_DOCKER_TESTS=1.
Check output: requested context/context-bench/core/bin/mapping-xlsx/mapping-csv/mqtt suites PASS after scoped fixes; adapter_agnostic PASS; 9 focused dictionary and 2 normal-CLI regressions PASS; final baseline reproduction PASS. Old cell captures remain byte-identical with only the added column projected out; full current CSV/XLSX rows including sort round-trip.
Check output: exact tutorial blocks run in Windows PowerShell: company flow hint appears; contradictory file is refused with both sources; SP/PV sort each 1 right, absent word 1 unsure, quantity unchanged. Draft/empty CLI score output also verified. Logs: `%TEMP%/kyubi-019-*.log` (initial failures retained, final scoped logs document resolution).
Tutorial: `docs/tutorials/019-dictionary.md`; uses disposable configuration and synthetic sets in testdata/dictionary; no PLC, Docker or live state needed.
Problems: Linux was not run. Ask proposals, rehearsal, edition locking/signatures and operator editing are future milestones, not claimed here. No adapters, tasks/lanes, owner WANT/rules, data, WAL state or local-demo script changed.

## Review
Verdict: REDO (r1). Commit 0bea7c7. Run here: fmt, workspace clippy, 960 tests (0 failed, with
020 in the tree), adapter_agnostic. Tutorial followed as written: all three parts matched.
Reviewer-held exam, older fields: shipped 826/35/1613 and draft 908/35/1531, unchanged from 013;
study and unseen older fields unchanged. Whole-word and case handling are right: SPEED, DISPLAY,
SETUP, RESET, VALUES, ALARMS and LVLSP stay unsure; sp / Sp / pv / ALM / CMD are found.
Fixes:
1. Sort is guessed with no revealing word. The two `source_pattern` rules in
   context/naming/industrial.toml turn any `..IC-nnn` tag into setpoint and any `..T-nnn` into
   reading (`Plant_FIC-101` -> setpoint). On unseen names that gives 77 right / 78 wrong; the Brief
   says such a name is unsure, never guessed. Remove sort-by-pattern from every pack (shipped and
   draft); sort comes only from a whole revealing word.
2. After 1, regenerate the baseline. Unseen sort wrong must be no higher than study sort wrong;
   if it is, report the counts and the cause without reading unseen tags. Add a test that a
   controller or transmitter tag with no sort word is unsure.
Order: do this before 021 (its Brief says so); own commit; set BUILT.
