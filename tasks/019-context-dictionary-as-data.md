# 019 — Context: the dictionary as data, and the sort of a signal
Status: BRIEF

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

## Review
