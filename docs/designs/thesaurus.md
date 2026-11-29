# The dictionary as a thesaurus on numbers (technical design, 2026-11-29)

Status: design, owner asked; reviewed. Not started: Codex is frozen, fixes come first.
Source of truth for "today": the code on main (kyubi-context, kyubi-collector, ontology/).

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
| Folded index per (group, language) | `folded word → {numbers}`: checks 1 and 2 |
| Frozen legacy lookup | old English slug → number, per group where a slug is ambiguous |
| Site overlay | site labels, site concepts, and `(number, folded word) → sites` for promotion |
| Match index | label similarity plus shape (group, broader, related, rules): check 3 |

## 3. Invariants and lifecycle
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
