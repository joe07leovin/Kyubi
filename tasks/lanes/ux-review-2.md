# UX review 2: the owner's review of the built screens
Status: BUILT

Branch: main-work/ux-review-2, from main. Never push to main. Web only.

## Why
The owner reviewed the built screens (2026-11-22, via the reviewer): a count still sits on the
Decisions rail item, some screenshots are stale (they show the word "Kyubi" where the logo is
now), regions say "Not available in this version", the fault banner shows on every screen, the
three grounds and the selected state are hard to tell apart, and Learning's right column and
Site's lower half are mostly empty.

## Build (one commit each, pushed)
1. Rail: no number on or beside the Decisions item; the count of waiting decisions stays for
   screen readers and on the Decisions screen itself.
2. No "Not available in this version" anywhere (owner 2026-11-22: "no 'Not available in this
   version': hide what isn't there"): a region, column, sentence or button for a feature Kyubi
   does not have is not drawn. This replaces the older rule (kyubi-ui-design skill, design
   system) that kept such regions in place; both are updated to say so.
3. The fault banner only on Home and Site; elsewhere a small red dot on the Site rail item says
   a fault is open (with the same sentence for screen readers).
4. Depth: the three grounds (page, panel, inset) and the selected state clearly apart, by token
   values only (tokens.css), both themes, contrast checked.
5. Empty areas: Learning's right column and Site's lower half tightened (no invented content).
6. Every built screenshot made again from this branch against the simulated front door, same
   names and sizes; the "before" pictures of ux-polish stay as they were (they are history).

## Built screens against v27 (owner: "we have a design system but it's not followed")
| Screen | Differed from v27 / design system | Now |
|---|---|---|
| All | look-alike grounds; states as red/gilt borders; hand-drawn icons; "not available"; count on Decisions | three grounds stepped apart; tinted state grounds; Lucide; hidden; no number |
| Home, Site | fault banner bordered, cramped title | tinted banner (only here), space under it |
| Learning | empty "Produces" column; secondary main action | curve or ranges fill it; primary when no banner here |
| Decisions | "soon" filters; two-line rows | hidden; name and address on one line |
| Model | sentence of text; Ontology "not available"; empty pager | removed; tab hidden; no pager on one page |
| First run, step 3 | cards squeezed into the login column | wide column, filters in a row, cards three across |
| Set-up, Schema | raw ids, nothing chosen, empty levels and types | pack cards, recommended chosen, tree, example, Customise |
| Home (Nexo layout), Model (tree layout) | v27 layout not built | proposed for the owner, not in this lane |

## Don't
Invent data or content to fill space. Change the engine. Change a layout's regions beyond
hiding what is not there and tightening.

## Check
Web type check, lint (stylelint, the style check), Vitest, contrast in both themes; the
screenshots looked at.

## Result
| Commit | What |
|---|---|
| 59b5335e | rail count gone; 5eef01c6, 94bc4d7f Lucide icons through one Icon (test refuses others) |
| 8c504a75 | tints by data-tone only; stylelint kyubi/edge-borders; tools/states.test.ts; grounds stepped apart |
| 8883d467, 3d9bfc98 | banner on Home and Site, red dot elsewhere; nothing "not available" (skill and design system updated) |
| a29406ff, caefb7cc | v27 fixes in the table above; first-run step 3 wide |
| f05b01dc | Schema step: pack cards from each pack's [card], one builder (kyubi-schema-choices) for engine and simulator |
| 0eb2c50f + last | 196 screenshots made again (tools/screens/shoot.mjs); pairs in docs/designs/v27/ux-review-2 |
| Checks | workspace clippy, architecture 43, changed crates' tests (one load-sensitive speed test passes alone), web 251 passed |
| Schema preview | the engine's `schema_preview` look: the pack's tree and one sample signal (topic and message) encoded by the real encoder, now its own crate `kyubi-payload` (MQTT output byte-identical: its golden fixtures unchanged); the step shows both read only, following the pack and customised levels |
| Catalogue | one `<Catalogue>` for schemas, first-run connectors, set-up Sources/Outputs and Settings › Packages: up to 3 suggested (schemas: the pack's recommended flag, no schema evidence yet; adapters: the package's suggested_for roles or the template's typical ones; discovery exposes no ports/protocols yet), search, category chips with counts (a schema's card `category`; an adapter's first card tag), a compact list windowed by our own code (no library) at the screens' `page_items`, ↑↓/Home/End/Enter, details on the right; tests bound 500 packs' render (300 ms) and typed search (1 s) |
| Decisions | new ground and tint values: body text (fg-2) on every ground and tint at least 4.7:1 (AA), selection ink 8:1 (computed; Cypress axe runs on the laptop); "whole view not live" still bands every screen; contract samples answer views the simulator lacks in screenshots |
| Redo round 2 | schema levels as chips and machine types always shown, tree and sample side by side; topic below the output's root (no "kokonoe", tested); "Output sample"; a suggestion shown once; Sources rows Add/Install, no ticks, live state; details only once picked; first-run ticks drawn; no EXAMPLE data ships (tested). Not built: finding sources on the network (main-work/finding-devices, unmerged, touches kyubi-core) — the section says nothing was found; setup-5 (Outputs) shot not remade |
