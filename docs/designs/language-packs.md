# Language packs (technical design, owner 2026-11-27)

Status: design for the builder. Slice 1 is specified here; later slices are named at the end.

## Why
A plant names its tags in its own language; each system Kyubi feeds wants labels in its own.
Translating system to system needs a translator per pair. Kyubi's model is the language in the
middle: every word of every language maps to the same ids, so each language is handled once,
as data. Nothing here is a translator service or a bus.

In Kyubi's own terms (owner 2026-11-25 and 2026-11-27): the central schema, Kyubi's ontology,
is neutral between ingress and egress and stays language-free: it holds ids only. A language
belongs to an edge, never to the centre: the in-edge schema of a source says which languages
its names are in, the out-edge schema of an output says which language its labels use. Both are
part of that edge's signed mapping contract. Nothing in this design adds a word of any language
to the central schema.

## What exists (read before building)
- The site dictionary, `context/dictionary/<id>.toml`: `[[equipment_classes]]` (name,
  description, synonyms), `[[signal_properties]]` (name, description, synonyms, isa_letter),
  `[[units]]` (code, display, measures). The names are the ids. Words are English only.
- The schema pack, `context/schema/common.toml`: link kinds with their words
  (`[links.feeds] forward = "feeds"`, back = "fed by").
- `ontology/ont-001.json`: the seeded source of the dictionary, every entry with `provenance`
  (source, source_id, licence). No labels in any other language are kept today.
- A dictionary may declare a relative `representation_folder`, inherited by child dictionaries.
  Language packs use the same selection pattern.
- Names are folded with `.trim().to_lowercase()` in many places in kyubi-context
  (`mapping_evidence.rs`, `dictionary_pack.rs` and others).

## The pack
A dictionary declares `language_folder = "languages"` (relative, inherited like
`representation_folder`). One file per language, named by its BCP 47 tag:

```toml
# context/dictionary/languages/pt.toml
language = "pt"
name = "Português"
dictionary = "ONT-001"          # the dictionary these ids belong to

[fold]                          # how words of this language are compared: data, not code
case = true
strip_marks = true              # nível = nivel
replace = [["ç", "c"]]          # ordered pairs applied before comparison
separators = ["_", "-", ".", " "]

[[equipment_classes]]
name = "pump"                   # must exist in the dictionary
label = "Bomba"
synonyms = ["bomba", "bba"]
provenance = [{ source = "Wikidata", source_id = "Q134574", licence = "CC0-1.0" }]

[[signal_properties]]
name = "level"
label = "Nível"
synonyms = ["nivel", "nvl"]

[[units]]
code = "degC"
display = "°C"

[[links]]
kind = "feeds"
forward = "alimenta"
back = "alimentado por"
```

Rules for the loader (kyubi-context, beside `dictionary_pack.rs`):
- every `name`, `code` and `kind` must exist in the dictionary or schema; an unknown one refuses
  the pack with its line;
- sizes are bounded by the existing dictionary limits; a word longer than the limit refuses;
- within one language a word that maps to two ids is kept as ambiguous: naming offers both and
  never picks silently;
- a site may add or override entries in its own language file (site pack), same precedence as
  site representations.

## Folding: one function
Add one `fold(word, &Fold)` in kyubi-context: Unicode NFKC, then the language's `[fold]` rules.
Route the word comparisons of naming through it (`mapping_evidence.rs` and the synonym index in
`dictionary_pack.rs`). The other `to_lowercase` calls compare ids, not words: leave them.
English gets a `[fold]` too (in the dictionary's base language file), so there is no
"default language" branch in code.

## In: naming
- A source has `languages` (a list; a plant mixes them). Proposed by Kyubi from the share of a
  source's name parts that match each language's word list, shown with that share, confirmed by
  a person where the naming pattern is confirmed (Site > Tags). Stored with the source's signed
  contract, so a change re-seals like any mapping change.
- Naming looks a name part up in the word lists of the source's languages, in order. The match
  is evidence like any other: `matched "fuellstand" (de) -> level`, with the language in the
  reason text and the confidence unchanged in kind.
- Text decoding: a source package whose wire does not define its text encoding gets a set-up
  field for it (advanced, default UTF-8). Kyubi never guesses an encoding; bytes that do not
  decode are refused records with the reason, not replaced characters.

## Out: labels
- The output's mapping record (docs/designs/output-mapping.md) gains `language`. The output's
  card says whether it can carry labels at all.
- Whoever renders for an output (an adapter, the generator) asks one function for a label:
  `label(id, language)` with the fallback order: the output's language, the site's language,
  the dictionary's base label, the id. The order is a setting; the function reports which step
  answered, so a screen can show "no Portuguese label yet" in the map's verdict.
- Number and date format are fields of the same mapping record, applied by the renderer.

## Filling the packs
`tools/seed_ontology`: a `languages` list in `ontology/sources.json`. For each entry the importer
follows its existing `provenance` source_id to sources that publish labels in that language and
keeps the label and alternative labels with their provenance. A source with no label in a
language contributes nothing: no machine translation, no invented word. The Result states the
coverage per language (how many of the 150 kinds, 79 meanings and 56 units have a label).

## What breaks, and the test for each
- Load: 20,000 points, two languages active: naming time and memory against today's, stated.
- Hostile input: oversized label; a word mapping to two ids; mixed scripts in one name; bidi
  control characters (refused); look-alike characters across scripts (flagged as evidence,
  never matched as equal); a language file naming an unknown id.
- A month of running: language packs are read at start and on a signed change only; no
  per-reading lookups by string (ids are resolved once per channel).
- Architecture test: no language tag and no word from any language file appears in `src`;
  the forbidden set is built from the packs.
- Proof: the proof site with German names and again with Portuguese names resolves to the same
  four kinds and meanings; two outputs of the same model show Portuguese and English labels.

## Files expected to change
`crates/kyubi-context` (loader, fold, naming evidence, label lookup), the mapping record and
card `[target]` (with the output-mapping engine), `tools/seed_ontology`, `ontology/sources.json`,
`context/dictionary/languages/*.toml`, tests. No language-specific Rust anywhere.

## Not in slice 1 (say so in the Result)
- Kyubi's own screens in other languages (`web/src/strings/en.ts` is the only text today).
- Rule sentences in other languages (`[grammar]` verbs are already data; a later slice).
- Free text (alarm messages, notes, documents): Ask proposes a translation, a person confirms,
  the original is kept.
