# Syntax engine: grammar packs, parser, autocomplete, diagnostics, inference
Status: IN PROGRESS, backend built 2026-11-22 (reviewer for the owner: backend only, no web
until the owner approves a mockup)

Branch: main-work/syntax-engine, from origin/main. Never push to main.

## Target
Crate `kyubi-syntax` (an engine library: depends on no other engine; reads the model's names
through its `Names` port): grammar packs as data (ISA-5.1 tags first), a state-machine parser
for a tag or a rule sentence, trie autocomplete over the real names, diagnostics with spans
(error with did-you-mean, warning for a placeholder, info for style and units), grammar
inference from examples, and one Look op `syntax_check {text, context, cursor}`.

## Design (decisions, the safer option)
| # | Decision |
|---|---|
| 1 | Packs are TOML (the repository's strict pack format, unknown keys refused), one file each, in the `syntax` data folder; a site's own pack in `syntax/` beside its configuration wins for the place its `syntax.toml` names. |
| 2 | The parser is greedy over segments; when that fails it reads again with each optional segment left out, once each (ISA `TS-1`: S is a modifier and a function). Bounded: segments + 1 readings. |
| 3 | Completion is depth first in name order (a name before the longer names it begins), so k answers cost about k times their length whatever the model's size; did-you-mean is a trie edit-distance walk, both bounded by `search_nodes`. |
| 4 | Real names are the mapping's tags and the plant's nodes, built once per mapping view; the fake front door answers Unsupported (no packs). |
| 5 | Inference proposes, never applies: a pack with `licence = "proposed: confirm before use"`. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| `kyubi-syntax` (settings, packs, parser, trie, diagnostics, inference), packs `isa-5.1-tags` and `rule-sentence`, `syntax_check` Look op (engine API, front door, fake: Unsupported), tutorial 046 | syntax 12 ok: ISA parts and meanings, TS-1 second reading, errors at their byte, lower case said, placeholder warning and did-you-mean, cursor offers, rule sentence words/names/units, 100,000 tags completed within counted work (prefix, answers and one bounded search), hostile 1 MB / control / 4 KB nesting bounded, 9 bad packs refused by name, inference 5 of 6 with outliers and too few refused; role-screen `syntax_check_reads_a_tag_against_the_places_grammar_and_completes_real_names`; architecture 45 ok (engine library, no engine dependency) | this |

## Not covered yet
- The screen (owner's mockup first); the web contract sample for `syntax_check`.
- Names come from the mapping's tags and plant nodes; measures and units from the dictionary are not names yet.
