# The dictionary as a thesaurus on numbers (technical design, 2026-11-29)

Status: revision 3, approved with four conditions (section 6). Steps 1a-1c-3 built on
main-work/thesaurus-only; B-H below are the plan, not built unless marked.
Source of truth for "today": the code on main (kyubi-context, kyubi-collector, ontology/).

## 0. Built so far (1a-1c-3)
- **1a** Links and rules by number in the shared dictionary (`broader`, `must_have`, `can_have`,
  `cannot_have`, `parts`, advisory hints); every key frozen to its registered number
  (`ontology/id-ranges.toml`, test `every_key_is_frozen_to_its_registered_number`).
- **1b** A pack's sentences name meanings by key or by any word of the pack's language, read
  through that language's index; a word naming a kind and a measure is refused as ambiguous.
- **1c-1** Imported meanings (mapping CSV/XLSX cells) typed as a word in any installed language,
  the key, or `#n` become the frozen key; a word naming two meanings is said, never guessed. The
  import reads the one site dictionary, the site's signed words applied once at workspace load.
- **1c-2** One words read for every screen: number, key and label in the site's language, in
  bounded pages and versioned (asked again only when the version changed).
- **1c-3** Screens show labels, held by number in the web app (`Concept`, `useConceptLabels`).
- Checks 1 and 2 at load and before signing (a whole decision is checked, not row by row); a
  language file without `[fold]` is refused; a signed word beats a shipped one; Cf characters
  and mixed-script words refused in language files; SQL readings store the measure's number and
  a versioned labels table keeps its label.

## 1. Problem (read in the code)
- `ontology/ont-001.json` → generated `context/dictionary/ont-001.toml`: 419 concepts, each with a
  permanent number, but the **key and every reference are English slugs**: `name = "tank"`,
  `parent = "vessel"`, `must_have = ["level"]`, a unit's `measures = "temperature"`, link kinds
  by name.
- Renaming an English word breaks every link and rule that names it; English is the primary key
  instead of one language among others.
- One flat English synonym list mixes real synonyms and abbreviations (`tk`, `tnk`).
- Labels per language already exist (`context/dictionary/languages/{en,pt,de}.toml`, keyed by
  number, each with its `[fold]` spelling rule). The loader
  (`kyubi-context/src/dictionary_pack.rs`) already refuses a reused number and a repeated word
  within a pack. Site wording: `kyubi-collector/src/site_language.rs`, `language_words.rs`
  (signed changes per dictionary and language).

## 2. Target

### A. Numeric concept graph (no language in it)
```
#134 [group: equipment]
  ├── broader   ──▶ #146
  ├── related   ──▶ #88
  └── must_have ──▶ #57
```
- Concepts, relation kinds and rule targets are numbers only. The relation kinds (broader,
  related, exact match, close match) are numbered concepts themselves, taking the next free
  numbers in ONT-001 beside the link kinds (417-419); they are never #1 or #2 (taken).
- `narrower` is derived from `broader` at load and never stored.
- Provenance and licence stay on every concept and every label, as today.

### B. Language files and the site file
- Language files stay TOML (`languages/<lang>.toml`), peers keyed by number:
  `en: #134 → pref "Tank", alt ["storage tank"], hidden ["tk", "tnk"], note "An open or closed…"`,
  `pt: #134 → pref "Tanque"`, `de: #134 → pref "Behälter", alt ["Tank"]`.
- The site file is signed like the site's other settings. It holds extra labels on shared
  numbers, and site-only concepts in the site's own number block (`ontology/id-ranges.toml`
  reserves the blocks, so a future shared number can never collide).

### In memory
| Structure | What it holds |
|---|---|
| Concept table `number → record` | group, links and rules (numbers), status, provenance |
| Narrower index `number → [number]` | derived from broader at load |
| Redirects `retired → surviving` | resolved transitively; a cycle is refused |
| Labels per language | pref, alt[], hidden[], note per number |
| Folded index per language | `folded word → {numbers}` (one index; a word naming meanings in two groups holds both): checks 1 and 2 |
| Frozen legacy lookup | old English slug → number, per group where a slug is ambiguous |
| Site overlay | site labels, site concepts, and `(number, folded word) → sites` for promotion |
| Match index | label similarity plus shape (group, broader, related, rules): check 3 |

## 3. Invariants and lifecycle
Comparison (built): every language file has a `[fold]` table or is refused at load. A word and
every pattern are folded alike: NFKC, full Unicode case folding, the file's substitutions, marks
removed only on the scripts `strip_marks` lists (never a kana's voicing mark), separators to one
space. Gap: unspaced scripts (Japanese, Chinese, Thai) are compared as one word, never segmented.
A site's signed word beats a shipped word for the same spelling, whatever the numbers. Outputs
store a meaning's number with readings and keep its label in a separate, versioned labels table.

### When a label took effect (built)
A label's effective time is proven by the sealed log, never guessed. Whenever the label of a
meaning in a language changes, for any cause (the site's decision, a pack installed or upgraded,
the first load), the collector seals one `LabelInForce` record (config/kinds.toml, code 39) in
the definitions log at that moment: the meaning, the language, the new label, its source, its
cause and the time (`labels_in_force.rs`). It is sealed where the collector takes the change: at
its start and at each workspace change its watch sees, whether the outputs run, wait or are held,
under the program's one writer of the log and by the program's clock. A site decision is dated
when the site signed it. A label already in force seals nothing, so a restart re-uses the records
and a decision that changes no label (refused, synonyms only) moves no time. A record is never
dated before the one it follows. An output only reads the records (followed from the last
position, so a look reads only what was sealed since): it dates its label row by that record's
time (`measure_label_since_ms`) and waits for a label whose change is not sealed yet; a label sent
without it is refused. The first record of a meaning and language is sealed at its first load
with that time: it is **the label in force when Kyubi first knew the meaning**, and readings older
than it are shown under it. A damaged record is refused, never read past. The rules book and the
schema list read past the definitions the kinds table lists for the definitions log that are not
theirs, and refuse any other kind.

1. **One word, one meaning per group (refused)**: within a (group, language), a folded word
   (pref, alt or hidden) resolves to at most one number. The error names both numbers.
2. **Same word, two groups (asked)**: allowed, marked ambiguous; Kyubi asks which, never guesses.
3. **Match before a new number (a person decides)**: before a site number is made, search by
   folded spelling, meaning (the row 28 index) and shape; propose "same as #n" or "close to #n";
   the decision is signed.
4. **Merge by redirect (append-only)**: a confirmed duplicate is retired with `replaced_by`;
   numbers are never reused; chains resolve.
5. **Hierarchy**: broader stays within its group and forms no cycle. Related and rules may cross
   groups (a machine's `must_have` points at a measurement) and are not cycle-checked.

### Growth
- A confirmed match adds the site's word as alt or hidden on #n in the signed site file.
- The same folded word on #n at several sites (counted at Nexo) becomes a candidate for the
  shared dictionary, through the same signed review. How many sites is a setting, not a constant.

## 4. What it touches
| Part | Change |
|---|---|
| Dictionary source and generator (`ontology/ont-001.json`, schema, `pack_format.py`) | links and rules by number; labels move to language files as pref/alt/hidden/note; checks 1 and 5 at build |
| `kyubi-context` (`dictionary_pack.rs`, `mapping_ontology.rs`, `language_fold.rs`, `shape_rules.rs`, `mapping_confidence.rs`, `mapping_evidence.rs`) | load the graph, derive narrower, resolve redirects, attach labels; checks 1, 2, 5 |
| `kyubi-context-contract` | concepts carried as numbers |
| `kyubi-collector` (`site_language.rs`, `language_words.rs`) | signed site file; checks 1-4 on every change; match search |
| Rules language, generator packs, output maps, mapping CSV/XLSX | store numbers; words through labels when shown or exported; old slugs through the frozen lookup |
| `kyubi-engine-api` (`language_terms.rs`), web language review | edit pref/alt/hidden/note; ambiguity prompts; merge and promotion queues |
| Tests | cycles and uniqueness, old-slug answers, site merge, promotion count |

Compatibility: sealed answers and mappings written with English slugs stay readable through the
frozen lookup; nothing new is written with a slug.

## 5. Order (after the freeze)
1. **Numbers inside, no screen change**: source, generator, loader, rules, mappings, frozen
   lookup; checks 1, 2, 5.
2. **Site file and lifecycle**: site concepts, match before a new number, merge, growth and
   promotion count (checks 3, 4).
3. **Screens**: review labels, ambiguity, merges and promotions.

## 6. Revision 3 plan (approved), B-H
- **B Storage by number.** Mappings, answers and rules store `#id`; the model is keyed by number;
  files and screens show "word (#n)". Import takes a word, a synonym, the key, `#n` or "word #n"
  (the number decides; a mismatch is reported). Key-based files are read and rewritten as one
  recorded, re-signed change. Sealed answers read through the frozen lookup; a retired key
  through `replaced_by`.
- **C Words only in language files.** Words, notes and hidden forms live in
  `languages/<lang>.toml`; `ont-001.toml` keeps numbers, groups and relations only.
- **D Blocks as data in `id-ranges.toml`.** Shipped packs keep fixed ranges (ONT-001 shrinks to
  its range), then a company range and a site range. Per-site blocks come from Nexo into the
  signed site settings, pre-issued for offline use. A full block refuses a new number and asks
  Nexo; register refuses a number outside the block; `retired`, `replaced_by`, `promoted_from`
  are recorded.
- **E Clashes.** Inside one shipped pack a shared word stays a build-time refusal
  (`dictionary_pack.rs` checks kept). Across packs it is a recorded clash: site > company >
  shipped; between shipped packs the later in the site's signed pack order wins for display (a
  missing or reordered order is tested). Each clash is a Decisions entry.
- **F Ambiguity.** A word naming two meanings becomes a Decisions question "choose A or B"; the
  signed per-site answer is remembered; the row stays unmapped until chosen. Decisions gains
  WordClashes and AmbiguousWords queries and commands, following KindsWaiting/reviewKindRule, a
  per-site signed store and a Decisions filter.
- **G Web keyed by number,** Words versioned (built in 1c-2/1c-3).
- **H Tests.** A 20,000-row import load test (bounded, measured), hostile input, collision,
  ambiguity, retired/`replaced_by`, blocks, key-file migration.

Conditions: (1) an already signed output keeps sending exactly what it was signed with until
re-signed, never live words; (2) an output without a signed contract sends the frozen key; SQL
per-kind views (`kyubi-sql-sink` `current.rs`), `equipment_class` values (`kyubi-collector`
`output_schemas.rs`) and `kyubi-role-generate` take names from the contract; (3) readers that
print kinds by key (`kyubi-base` `ontology_show.rs`) read through Words; every number in
`context/templates/*.toml` and `context/schema/*.toml` resolves to a word in each shipped
language, and those packs move to numbers; (4) duplicates inside one pack stay refusals; only
cross-pack clashes become recorded clashes; pack order comes from signed settings.

Out of scope (follow-up): OPC UA output naming, XLSX export by number, output language packs
reading keys.
