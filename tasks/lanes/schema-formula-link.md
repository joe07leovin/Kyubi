# Schema-formula link: computed fields, roll-ups from parts, groups
Status: BRIEF (known hole 15b)

Branch: main-work/schema-formula-link, from main-work/formula-engine. Never push to main.

## Why
Owner 2026-11-22: schema computed fields pointing at formula results (per work unit / work
centre / site); formula roll-up rules (from parts, never averaging percentages; by model groups;
OTIF by order attributes); groups as a model feature; a formula design screen (live values,
why-breakdown, replay). Today a line figure is the mean of its machines' percentages (the
shipped line OEE does exactly that), members are listed by hand, OTIF cannot be split by
customer or product, and a schema cannot say "this place shows that figure".

## Covers / does not cover
Covers:
1. Roll-ups from parts: a pack that averages a ratio over members (`mean(over: things, of: x)`
   with x a ratio or percentage) is refused at load with the reason; the shipped OEE pack
   computes a line figure as the sum of its machines' parts over the sum of their wholes.
2. Groups: an instance carries attributes (`work_centre = "line-1"`), and a group instance takes
   as members every bound instance whose attributes match its `members_where`; re-resolved on
   every bind, capped by `max_members`. The engine knows no attribute names.
3. Records by attribute: a business-record input may filter on fields
   (`/customer = "acme"`); only matching records feed it, so OTIF per customer is a binding.
4. Schema computed fields: a schema pack's `[[computed]]` (id, label, formula, at = a level of
   the pack), checked against the pack's levels; the formula catalogue checks each named
   formula exists; the field's value for a place is the formula's Look for the instance named
   by that place's path up to `at`.
5. Why and replay: the engine explains one figure (each input and formula it read in that
   window, with its value or the gap's reason) and replays a closed window still kept without
   sealing anything.
Not here: the formula design screen (web): its engine side (live values = the Look,
why-breakdown, replay) is built here; the page itself is the next lane. Groups drawn from the
model graph itself (here they come from instance attributes in the bindings). Sealing on the
bus (R1 wiring).

## Build on
kyubi-formula (packs, engine, Look); the rules evaluator's `over: things` aggregates; schema
packs in kyubi-context (levels, composition); kyubi_business observations.

## Build (each step pushed)
1. This brief.
2. Roll-up check and the OEE pack from parts.
3. Groups by attributes; record filters.
4. Schema `[[computed]]` and the catalogue check; computed lookup.
5. Why and replay; tests; tutorial 046; Result.

## What breaks (rules 14)
- Hostile pack or binding: a ratio averaged, a filter on a bad pointer, too many attributes or
  filters, a computed field at an unknown level or naming an unknown formula: refused at load
  with the reason; nothing of it runs.
- Load: group membership is re-resolved per bind (bounded by instances x attributes); a record
  is checked against at most `max_filters` pointers per listener.
- Growth: attributes, filters and computed fields are capped in settings.

## Settings, not code
`config/formula.toml`: `max_attributes`, `max_filters`, `explain_items`. Group keys, filters and
computed fields are binding and pack data.

## Don't
Touch kyubi-core or the contract crates. Name a KPI in code. A second evaluator.

## Decisions taken as the safer option
- Never average a ratio: refused at load, not silently re-weighted; the pack says the parts.
- A computed field whose place has no bound instance is a gap with that reason, never zero.

## Result
