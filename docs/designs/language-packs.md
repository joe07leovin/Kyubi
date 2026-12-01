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

## Ids are numbers (owner 2026-11-27)
The central schema must not lean on any language, and today its ids are English words ("pump",
"level"). From this slice on, identity is a number and English is one label file among others.
Done at the boundary, not as a rewrite:
1. Every kind, meaning, unit and link kind gets a permanent `id` (an unsigned 32-bit number) in
   its dictionary or schema entry. `ontology/id-ranges.toml` gives each pack its own block
   (the core ontology, each sector pack, a block per site for site-defined entries), so numbers
   never collide and a number alone identifies a concept everywhere.
2. An id is never changed and never reused. A retired concept leaves its number in a `retired`
   list with what replaced it. Test: against the committed registry, every id that existed
   before still means the same entry or is retired; two entries never share an id; every id is
   inside its pack's block.
3. Language files refer to concepts by `id` only. English becomes `languages/en.toml`: the
   dictionary's `synonyms` move there by a one-time tool, and a test then forbids `synonyms`
   in the dictionary file. The loader fills the existing in-memory word index from the language
   files, so the naming code that reads that index does not change.
4. The existing `name` ("pump") stays in the dictionary as an alias: today's code, mappings,
   rule sentences and sealed records that say "pump" keep resolving. Nothing already written
   has to be rewritten.
5. Promotion (a site concept becomes part of a shared pack): the receiving pack registers a new
   id in its own block with `promoted_from = <site id>`. The site id is never copied, changed or
   reused: it moves to the site's `retired` list with `replaced_by = <pack id>`, and every lookup
   of the old number resolves to the new one (one hop; a chain or a cycle refuses the registry).
   So a concept has one live identity, and everything sealed under the site number still reads.
   Another site that defined the same concept on its own is joined the same way, by a confirmed
   `replaced_by`, never by guessing from the name.
Not in this slice: writing the number into contracts, outputs and the sealed log beside the
name (next, additive), and code no longer relying on names at all (last, once).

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
strip_marks = ["Latin"]              # nível = nivel (marks on Latin letters only)
replace = [["ç", "c"]]          # ordered pairs applied before comparison
separators = ["_", "-", ".", " "]

[[equipment_classes]]
id = 1042                       # pump; must exist in the dictionary
label = "Bomba"
synonyms = ["bomba", "bba"]
provenance = [{ source = "Wikidata", source_id = "Q134574", licence = "CC0-1.0" }]

[[signal_properties]]
id = 2007                       # level
label = "Nível"
synonyms = ["nivel", "nvl"]

[[units]]
id = 3011                       # degC
display = "°C"

[[links]]
id = 4001                       # feeds
forward = "alimenta"
back = "alimentado por"
```

Rules for the loader (kyubi-context, beside `dictionary_pack.rs`):
- every `id` must exist in the dictionary or schema; an unknown one refuses the pack with its
  line (the trailing comment is for people and is not read; the numbers above are examples);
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
  the dictionary's base language file, then the alias name. The order is a setting; the function reports which step
  answered, so a screen can show "no Portuguese label yet" in the map's verdict.
- Number and date format are fields of the same mapping record, applied by the renderer.

## Filling the packs
`tools/seed_ontology`: a `languages` list in `ontology/sources.json`. For each entry the importer
follows its existing `provenance` source_id to sources that publish labels in that language and
keeps the label and alternative labels with their provenance. A source with no label in a
language contributes nothing: no machine translation, no invented word. The Result states the
coverage per language (how many of the 150 kinds, 79 meanings and 56 units have a label).

## The term table (owner 2026-11-27)
How a plant fills a language, the way SCADA engineers already work: everything is written once
in the base language, and one table per language lists every term (kinds, meanings, units, link
words, and later whole sentences) with its id, the base-language text and the translation.
- The table is a view over the language file, nothing else is stored.
- Each row: translation typed in, or empty. Rows found in public sources arrive pre-filled as
  proposals with their source; a typed or imported row is the person's and wins.
- Export and import as a file (CSV and XLSX through the existing mapping readers), keyed by id,
  so a translator works outside Kyubi. Import is a signed change: unknown ids and over-long
  text are refused per row with the reason, the rest is applied.
- The table shows coverage (filled of total) and which outputs use the language.
- A site's table overrides the pack's; a confirmed site row can be promoted to the pack like
  any site concept.

## Kyubi fills the table, a person only reviews (owner 2026-11-27: hybrid, not manual)
The table is never an empty form. Every row arrives with a proposal and its reason, from three
proposers that run in this order and are plugged in the same way (a new proposer is a pack or a
provider, not a code change):
1. Public source: a label found by a shared identifier. Evidence: the source and its id.
2. The plant itself: a word seen in this site's tag names or documents where the tag is already
   confirmed as that concept (the plant's own usage, the strongest evidence for that site).
3. Translation through the Ask provider, given the term's description, its kind and two
   neighbouring terms as context, so "level" is the filling level and not a floor. Evidence:
   "translated", with the provider named. With no provider (offline site) this step is skipped.
Rows are grouped like names are today: Sure (two proposers agree, or a source by identifier),
Likely (one proposer), Unknown (none, or proposers disagree: both shown). One action accepts
all Sure rows; Likely rows are read and accepted as a group; only Unknown rows are typed.
Nothing proposed is used for naming or labels until accepted; an accepted row records who
accepted it and what the evidence was. Typing and file import stay, as the way out, not the way in.
This replaces the earlier "no machine translation" line for proposals only: a translated word
is never written into a pack unaccepted.

## Where it shows (owner agreed 2026-11-27)
One new tab and two fields; no other screen.
- Model > Languages: list of languages with coverage on the left (list-detail, as Schemas); on
  the right the selected language's terms in the Sure / Likely / Unknown groups of Site > Tags,
  with accept-all, export and import. A site's own words are overrides shown in the same tab.
- Site > Tags: the source's languages, proposed with their share, confirmed where the naming
  pattern is confirmed. Part of the in mapping.
- "What goes into this output": the label language, with the count of labels still missing
  and a link to the tab. Part of the out mapping.
In and out stay two mappings, signed separately, built from the same parts; they are not
combined. No language setting on an adapter.

## What breaks, and the test for each
- Load: 20,000 points, two languages active: naming time and memory against today's, stated.
- Hostile input: oversized label; a word mapping to two ids; mixed scripts in one name; bidi
  control characters (refused); look-alike characters across scripts (flagged as evidence,
  never matched as equal); a language file naming an unknown id.
- A month of running: language packs are read at start and on a signed change only; no
  per-reading lookups by string (ids are resolved once per channel).
- Architecture test: in the code that names things or chooses labels (the naming and label
  modules of kyubi-context, kyubi-generator, kyubi-role-generate and callers of the label
  lookup; the covered modules are listed in the test's settings with a reason each), no
  language tag and no word of three or more characters from any language file appears as a
  string literal. The forbidden set is built from the packs. Persisted keys and protocol
  settings elsewhere (for example a cursor key or an IEC 104 window named "k") are not
  covered and are not renamed.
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

---

## Model › Languages review

Both versions open the same Portuguese maintenance-display pack with five terms to review and two previously accepted terms. The seven numeric IDs are illustrative. Pick the layout that makes it easiest to see coverage, find a disputed term and understand the evidence before accepting it.

The four pilot thumbnails show the warm-white ground and toolbar polish. Mini proof 03e3b7ad passed all 93 browser tests. [Proposed type scale](https://github.com/joe07leovin/Kyubi/blob/51292afd/docs/designs/design-system-additions.md)

| View | [A · Current design](model-languages.html) | [B · Revised hierarchy pilot](model-languages-pilot.html) |
|---|---|---|
| Desktop · light | [![Current design at 1366x768 in light mode](model-languages.review-1366x768-light.png)](model-languages.review-1366x768-light.png) | [![Hierarchy pilot at 1366x768 in light mode](model-languages-pilot.review-1366x768-light.png)](model-languages-pilot.review-1366x768-light.png) |
| Desktop · night | [![Current design at 1366x768 in night mode](model-languages.review-1366x768-night.png)](model-languages.review-1366x768-night.png) | [![Hierarchy pilot at 1366x768 in night mode](model-languages-pilot.review-1366x768-night.png)](model-languages-pilot.review-1366x768-night.png) |
| Phone · light | [![Current design at 390x844 in light mode](model-languages.review-390x844-light.png)](model-languages.review-390x844-light.png) | [![Hierarchy pilot at 390x844 in light mode](model-languages-pilot.review-390x844-light.png)](model-languages-pilot.review-390x844-light.png) |
| Phone · night | [![Current design at 390x844 in night mode](model-languages.review-390x844-night.png)](model-languages.review-390x844-night.png) | [![Hierarchy pilot at 390x844 in night mode](model-languages-pilot.review-390x844-night.png)](model-languages-pilot.review-390x844-night.png) |

**Compare the same decision.** In pt-PT, find *Drive* under Unknown. Select the drawing’s wording, the provider’s wording, or enter the local term. Accept it and open **Accepted** to see its attribution. Try a refusal on a different row and use **All** to find it again. [Design notes and type tokens](model-languages-notes.html) explain the revised pilot.

**Regional lookup requirement.** Store accepted wording by numeric concept ID and full language tag. Resolve the exact tag, then its base language, then the site default. For example, use pt-PT → pt → en when English is the default. The mock shows *Caudal* for Portugal and *Vazão* for Brazil. Sibling regional packs keep their own wording.

Open a thumbnail for the full-page mini capture. The HTML versions support interaction; refreshing restores their sample data. The notes page includes the source and output language examples.

### Working table and accepted pilot

The working German table reads from the disposable engine at `#/model?tab=languages&language=de`. The filtered view searches for *Zentrifugalpumpe*. The empty view shows a search with no matches. Mini revision `dae21259` passed all three states at both viewport sizes.

| View | Accepted pilot | Filled | Filtered | Empty |
|---|---|---|---|---|
| Desktop | [![Desktop accepted pilot](model-languages-pilot.review-1366x768-light.png)](model-languages-pilot.review-1366x768-light.png) | [![Desktop filled table](model-languages.built-filled-1366x768-light.png)](model-languages.built-filled-1366x768-light.png) | [![Desktop filtered table](model-languages.built-filtered-1366x768-light.png)](model-languages.built-filtered-1366x768-light.png) | [![Desktop empty table](model-languages.built-empty-1366x768-light.png)](model-languages.built-empty-1366x768-light.png) |
| Phone | [![Phone accepted pilot](model-languages-pilot.review-390x844-light.png)](model-languages-pilot.review-390x844-light.png) | [![Phone filled table](model-languages.built-filled-390x844-light.png)](model-languages.built-filled-390x844-light.png) | [![Phone filtered table](model-languages.built-filtered-390x844-light.png)](model-languages.built-filtered-390x844-light.png) | [![Phone empty table](model-languages.built-empty-390x844-light.png)](model-languages.built-empty-390x844-light.png) |
