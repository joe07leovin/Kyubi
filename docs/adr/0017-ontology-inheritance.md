# ADR 0017: Ontology inheritance ("is a")

> **Current reading (2026-11-08):** Pure inheritance/effective rules and checking exist; planned
> evidence weights, learned classification and complete workflow should not be inferred from the
> Proposed record. Model bindings and ontology rules remain distinct.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed
- **Date:** 2026-11-01
- **Milestone:** Ontology rules (after M2c, M6 Kyubi Host and the minimal M3b, before M6c; part 1 of inheritance done)

## Context

ONT-001 machine types (and measures) already name a `parent` (`reactor`
is a kind of `vessel`), but only for display. Questions like "all
vessels" need the relation to be transitive and in one place. Plants
write many specific types; a rule written once for `vessel` should
cover `reactor` and `crystallizer`.

## Decision

- **Core** (`kyubi-core::mapping_ontology`): `Term.parent`,
  `Ontology::is_a(class, ancestor)` (transitive and reflexive; false for
  unknown names) and `Ontology::descendants(class)` (strictly below, any
  depth, list order). Pure; bounded walk, so a bad cycle cannot hang.
- **CLI:** `kyubi model show --class vessel` lists equipment whose
  machine type is `vessel` or below; `kyubi ontology show` prints the
  tree before each table. Both read only.
- **What inherits** (added in the Ontology evidence milestone, not
  here): expected measures, rules and default units. A child gets its
  ancestors' and may add its own.
- **What does not inherit:** synonyms (`TK` means tank, not every
  vessel) and meaning (each term's description is its own).
- **Child may add, never contradict:** checked when the file loads. Now:
  a parent must be in the same list and no term may be its own ancestor.
  When the inheritable fields exist, the same load check refuses a child
  that contradicts one (the file is then unusable and the shipped lists
  are used, with a warning, as for any invalid file).

## Consequences

- One definition of "kind of"; checks and views must use it, not
  re-walk parents.
- Inheritance applies to the ontology only; the mapping and sealed
  records are unchanged (ADR 0009: mapping stays outside the hash).
- Until the evidence milestone the contradiction check covers cycles
  only; there is nothing else yet to contradict.

## Rules (decided 2026-11-01)

Where this differs from the text above, this section wins. "Evidence
fields" above means the rule fields below.

- **Rule fields on a machine type:** `must_have`, `can_have`,
  `cannot_have` (measure names) and `parts` (expected part types). Inherit
  by adding: a child gets its ancestors' lists and may add its own.
- **Never contradict:** checked on load. A child may not put in
  `cannot_have` a measure an ancestor has in `must_have` or `can_have`, nor
  the reverse. A bad file is refused and the shipped lists are used, with a
  warning.
- **Warnings, never errors:** the mapping check warns when a must-have
  measure is missing on a machine or a cannot-have is present. A rule is a
  hint from the ontology, not a gate.
- **Feedback:** the workbook gets a Check column (the rule finding), a Rule
  answer column (`Fix later`, `Correct as is`, `Wrong machine type`) and a
  Note. `Correct as is` is stored as a **rule exception** (machine, rule,
  note). `kyubi ontology rule-proposals` lists proposals built from the
  exceptions with plain counts (how many machines of a type, how many
  excepted). It changes nothing: **ONT-001 is never changed
  automatically**; a person edits it.
- **No ML, no clustering in Kyubi.** Counts only. Analysis beyond
  counting happens outside, on exported data.

| Step | Deliverable |
|---|---|
| 1 | Rule fields, schema, seed rules for the 12 ONT-001 classes |
| 2 | Inheritance: add, never contradict, checked on load |
| 3 | Mapping check warnings: missing must-have, present cannot-have |
| 4 | `ontology show` as Kind · Must · Can · Can't · Parts; export flags missing must-haves |
| 5 | Rule feedback: Check, Rule answer, Note; exceptions; `ontology rule-proposals` |
| 6 | Evidence & weights (below) |

## Evidence & weights (step 6, decided 2026-11-01)

Where this differs from the text above, this section wins.

- **Two layers.** *Rules* (ONT-001: `must_have`, `can_have`, `cannot_have`,
  `parts`) are human-approved and unweighted. *Evidence* is counted and
  weighted, and sits beside the rules; it never edits them.
- **Seed priors.** Each seed rule carries a prior as pseudo-counts per
  edge (kind, measure): must-have level 10/10, can-have pressure 3/10.
- **Every human decision is evidence.** Confirm strengthens the edge.
  Correct moves weight from the old kind/measure to the chosen one.
  "Correct as is" on a rule warning weakens that rule. "No" on a tag is
  neutral (nothing counted).
- **New kinds.** A kind with a parent starts from the parent's weights,
  scaled down; without a parent it starts empty (Low confidence).
- **Never stored as truth.** Weights are recomputed every time from seed
  priors plus the mapping history (ADR 0009), so they are reproducible and
  auditable. Computed per site and combined; each site's influence on the
  combined weight is capped.
- **Used for:** ranking pre-fill guesses and expected signals; Confidence;
  grouping kinds with similar signal sets by plain set overlap (no ML, no
  clustering algorithm: this refines "no ML" above, which still bans
  learned models); rule proposals. **ONT-001 is never changed
  automatically**; a person edits it.

## Refinements (owner, 2026-11-11)

Where this differs from the text above, this section wins.

- **ONT-001 is a sample, not the seed.** Today only `tank` and `vessel` carry rules; the other
  ten classes have none and `cannot_have` is unused. The real seed is context edition 1, built
  from the 2a3a3 gap list (public sets plus generator) and reviewed by our OT engineer
  (WANT 2a3a4); pilot decisions produce shipped seed v2 (WANT 2a3a5).
- **No fallback.** "A bad file is refused and the shipped lists are used" above is replaced by
  WANT 2a3a4: an invalid or unknown edition stops the site.
- **Nothing loaded must work.** An empty dictionary is a valid state: no guesses, every row
  unsure, no error (rules.md #10). It is also the baseline that 2a3a3 scores.
- **Seed tiers (step 6), as data, never in code.** A prior is a Yes bucket and a No bucket of
  pretend machines, 10 in total; belief = Yes / (Yes + No):

  | Tier | Yes | No | Starts at |
  |---|---|---|---|
  | must-have | 9.5 | 0.5 | 0.95 |
  | part. must-have | 7.5 | 2.5 | 0.75 |
  | can-have | 3.0 | 7.0 | 0.30 |
  | cannot-have | 0.2 | 9.8 | 0.02 |

  This replaces "must-have level 10/10, can-have pressure 3/10". Neither bucket is ever 0.0, so
  no belief is fixed at 0 or 1 and a site's evidence can always overturn a seed.
- **Counted per machine, not per tag:** Yes = machines of the class that have the measure,
  No = machines of the class that lack it.
- **Where it is built:** the sentence grammar for these rules is WANT 2a3a3b; step 6 (the
  tiers and counting above) is WANT 2a3a4b. The four tiers are the grammar's four verbs:
  must have, usually has (part. must-have), can have, must not have.
- **Open, decide when step 6 is briefed:** (a) the starting buckets for a pair no tier covers
  (proposed: 0.5 / 0.5, worth one machine, so real machines outweigh it at once); (b) when a
  machine counts as "lacks it" (proposed: only once its review is complete; an unmapped tag is
  not evidence of absence); (c) which `if` conditions are allowed beyond "has a part" or "has a measure".
