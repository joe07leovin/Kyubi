# The dictionary as a thesaurus on numbers (technical design, 2026-11-29)

Status: design, owner asked. Not started (Codex frozen; fixes first).

## What it is today (read in the code, 2026-11-29)
- `ontology/ont-001.json` (419 concepts) → generated `context/dictionary/ont-001.toml`: each
  concept has a permanent number (`id`), but its **key and every reference are English slugs**:
  `name = "tank"`, `parent = "vessel"`, `must_have = ["level"]`, a unit's `measures =
  "temperature"`, link kinds by name. Synonyms are one English list mixing real synonyms and
  abbreviations (`tk`, `tnk`).
- Labels per language: `context/dictionary/languages/{en,pt,de}.toml`, keyed by number, each
  with its spelling rule (`[fold]`: case, accents, separators).
- Loader `kyubi-context/src/dictionary_pack.rs`: refuses a reused number, a repeated word in a
  pack, a repeated unit spelling or classification letter.
- In memory `kyubi-context/src/mapping_ontology.rs::Term`: name, synonyms, parent and rules as
  slugs.
- The site's own words: `kyubi-collector/src/site_language.rs`, `language_words.rs` (signed
  wording changes per dictionary and language; arriving with the languages work).
- Answers ("tag X is pump P-10"): signed evidence in the log (layer 3).

Gaps: English is special (relations point at English words; renaming one breaks them);
abbreviations and synonyms are mixed; no narrower/related; nothing stops two meanings sharing a
word across files, or a site making a second number for a meaning that exists.

## What it becomes
```
 CONCEPT  #134  group: equipment   status: active | retired → replaced_by #n
          broader → #146            related → #88        parts → #…
          rules: must_have #57 (level), can_have #… (all numbers)
 LABELS   per language file, on the number:
          en  pref "Tank"   alt "storage tank"   hidden "tk", "tnk"   note "An open or closed…"
          pt  pref "Tanque" …        de  pref "Behälter"  alt "Tank" …
 SITE     signed site file: more labels on shared numbers; site concepts in the site's own
          number block, each with broader → a shared number and exact/close match if any
```
- Relations are numbers. The relation kinds are numbered concepts too (broader, related, exact
  match, close match), beside the link kinds (417-419).
- Narrower is never stored: it is derived from broader.
- A slug stays only as a frozen lookup (old slug → number) so sealed answers and mappings
  written with slugs still resolve; nothing new is written with one.

## Duplicates and overlaps: the checks (loader and every site change)
1. **One word, one meaning per group**: in a language, after its fold, a word (pref, alt or
   hidden) points at one number within a group. Refused otherwise, naming both numbers.
2. **Same word, two groups** (unit the measure vs unit the ISA-88 level): allowed, marked
   ambiguous; the resolver asks, never guesses.
3. **Before a site makes a number**: match by spelling (fold), labels, meaning (the same index as
   autocomplete by meaning, row 28) and shape (same broader, same required measures). A match is
   proposed as "same as #n" or "close to #n"; a person decides; the decision is signed.
4. **An overlap found later is merged**: the site number is retired with `replaced_by`; numbers
   are never reused; chains resolve; a cycle is refused.
5. **Hierarchy**: broader stays within its group; no cycles.

## How it grows
A confirmed answer that ties a site word to a number proposes it as a site label (alt or
hidden) on that number, signed with the answer. The same site label on several sites (seen at
Nexo) becomes a candidate for the shared dictionary, through the same signed review.

## What it touches
| Part | Change |
|---|---|
| `ontology/ont-001.json`, `ont-001.schema.json`, `pack_format.py` | relations and rules by number; labels and synonyms move to language files as pref/alt/hidden/note |
| `context/dictionary/ont-001.toml`, `languages/*.toml` | regenerated; language files gain alt, hidden, note |
| `kyubi-context` (`dictionary_pack.rs`, `mapping_ontology.rs`, `language_fold.rs`, `shape_rules.rs`, `mapping_confidence.rs`, `mapping_evidence.rs`) | load by number; checks 1, 2, 5; `Term` holds numbers; words resolved through labels |
| `kyubi-context-contract` | concepts carried as numbers in the contract |
| `kyubi-collector` (`site_language.rs`, `language_words.rs`) | site labels and site concepts in the signed site file; checks 1-4 on every change |
| `kyubi-rules-lang`, generator packs, output maps, mapping CSV/XLSX | read words through labels; store numbers; old slugs through the frozen lookup |
| `kyubi-engine-api` (`language_terms.rs`), web language review | show and sign pref/alt/hidden/note and matches |
| Tests | dictionary, naming bench, packs; new tests for checks 1-5 and old-slug answers |

## Order
1. Numbers inside: relations by number, label roles in the files, checks 1, 2, 5. Nothing
   changes on screen.
2. Site concepts, match before a new number, merge (checks 3, 4), growth from answers.
3. Screens: review and sign labels and matches.
