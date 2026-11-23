# Naming UI: Site › Tags and name checking (owner-approved mockups)
Status: BUILT 2026-11-23, waiting for review (reviewer for the owner; branched from
main-work/release-0.3, which owns the web: rebase when it lands)

Branch: main-work/naming-ui. Never push to main.

## Target
Two owner-approved mockups, built: docs/designs/site-tags.html (Site › Tags: the naming pattern
read from the tag names, one card per position, "fit the pattern → Place all N", "don't fit →
Review", row selection with a bulk bar, placed as one audited group with Undo; set-up step 4
opens it with a step band) and docs/designs/name-checking.html (Rules and Ask: red, amber and
blue lines with their fixes, the site's real names offered while typing, sending blocked while
a name is red). Backend: kyubi-syntax (`syntax_check`, the naming pattern); placing goes through
the mapping's review and apply, never direct.

## Design (decisions, the safer option)
| # | Decision |
|---|---|
| 1 | Rules and Ask are free text, not a fixed sentence: a `scan` pack (`names-in-text`) reads every tag-like word with the site's tag grammar and its names, and every unit against how the site writes it. |
| 2 | Red is a name that is not valid, or one edit from a real name (a typo, with the fix); amber is a valid name the site does not have (a placeholder); blue is style or a unit. The mockup's own red/amber split was example data; this rule is a setting (`typo` in syntax.toml). |
| 3 | Kyubi does not guess which level a position is on a real box (only a person knows); Place stays disabled until one position names a level. The simulator suggests the EXAMPLE's levels and meanings. |
| 4 | Placing all sends the pattern with the count and digest of exactly the fitting tags shown; the engine refuses a set that changed. It is sealed as one confirmed group (NamesConfirmed) and one mapping change. Undo is a second change that puts those tags back to wait (marked for a new look), never history rewritten. |
| 5 | A value's unit is shown only when every tag with it shares one (SPD: rpm); else its count. |
| 6 | One primary action per screen: Place all is primary unless the fault banner's action shows; Accept selected is secondary. |
| 7 | Set-up step 4 opens Site › Tags (`from=setup`) with its step band and foot; the old in-step naming parts stay on Model › Names. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| kyubi-syntax: scan packs, labelled names, fixes, typo setting; pattern.rs (read, propose, check, place) | syntax 14 ok (free text red/amber/blue with fixes, completion with labels, hostile bounded; pattern read, typed positions, units, misfits by reason) | backend |
| Engine API `tag_pattern`, `Place`/`Unplace` edits; front door (real: mapping review/apply, sealed group; simulator: EXAMPLE Dublin, 1,240 tags) | role-screen `site_tags_reads_the_naming_pattern_places_all_that_fit_as_one_group_and_undoes_it`, `syntax_check_…`; front-door `the_example_site_reads_as_dublin_…`; contract samples | backend |
| Web: Site › Tags, CheckedText in Ask for a rule and Ask the data, Table selection, step band; strings in en.ts, tokens only, states by tint | vitest: Tags 6, CheckedText 4, AskRule 7 (red blocks sending); Cypress naming.cy.ts 4 ok, pictures beside each mockup (docs/designs/*.built-*.png, light and dark, 1280x720 and 1366x768) | web |

| Review 1 (reviewer 2026-11-23): panels 24 padded with section titles; each position a card (bg-3, edge-3, radius 8, padding 16), its select sized to its word; meanings fluid; one count source ("1,198 of the 1,240 names have them"); no fault banner during set-up (the step band only); checkbox column 40, the header row pinned under the top bar; Rules shows its list and a full-width New rule box (Save rule primary, blocked while red), never a dead line; the word being typed is judged after a pause; names match in any case and are written as the site writes them; the box is 3 lines and grows | vitest 284 ok (typing pause and recasing, the Rules box without rules); syntax 14 ok (case-insensitive tokens); Cypress naming 4 ok, pictures again | review 1 |
| Review 2: the rule list leads Rules; the New rule box opens from New rule (and by itself where no rule is kept) and closes; 16 px under the step band, search and tabs on one baseline; the screenshots' EXAMPLE rule times are now | vitest 285 ok (list first, box opens and closes); Cypress naming 4 ok, pictures again | review 2 |

## Not covered yet
- Meanings are each value itself on a real box (no dictionary suggestion yet); the simulator shows the EXAMPLE's.
- No reader back from FUXA-style object tags; misfit "Review" lists them with Kyubi's guess, placing uses the existing evidence.
