# Source mapping (inbound contracts)

Branch: main-work/source-mapping (from main-work/output-mapping). Spec:
docs/designs/output-mapping.md section 2c (one central schema; ingress = edge schema + mapping in).
Never push to main or main-work/output-mapping.

## Why
A source's names are placed on Tags by a pattern nobody can see as a contract: when the source
changes shape (a new path level, a renamed device) its new tags are placed by guess or not at
all, silently. The mapping in becomes the same sealed contract as the mapping out.

## Build (each step pushed)
1. Inbound contract: the outbound `Contract`/`Line` read the other way (`direction = "in"`), a
   pin maps one value of a source field to one value of a central part; the source's shape is
   an edge schema `[address]`; edge schemas for Sparkplug paths, an OPC UA tree, a company's
   tag names and IEC 81346 designations (data).
2. Proposal: from the naming pattern on Tags, the source card's edge schema, the places already
   confirmed and Kyubi's guesses; a person signs it (review, apply, seal; no second signer).
   Upgrade keeps every placed tag (reproduced by the contract, or kept as it is).
3. Messy names and documents: Kyubi's guess pins the whole name through the same lines.
4. Screen: the source's map on its own page (Site › In › source › What goes where), built from
   the output map's parts (MapGroup, MapRow, InlinePicker, PayloadPreview, Aperture): the
   source field on the left, the central part on the right, the example the engine read; a
   verdict from `source_contracts`; the tags that wait listed with "contract broken: ...";
   a proposal signed by its digest.
5. Drift: a name the contract does not read waits unplaced with "contract broken: ...", only
   that tag; a Decision lists the source. Other tags keep flowing.
6. Tests: Sparkplug births, OPC UA tree, hostile names and contracts, load, upgrade; simulator
   applies inbound edits; Cypress walk; screenshots.

## What breaks (rules.md 14)
- Hostile names (huge, deep, empty level, control characters, injection-like text, unicode,
  duplicates): wait "refused: ..." or are plain values; never run, never a crash.
- A huge or wrong contract (unknown field or part, too many pins, a copy line, a part from two
  fields): refused whole at review.
- A changed source (new level, renamed device): only those tags wait; the rest place.
- Load: 200k names sorted, each exactly once.

## Check
`cargo test -p kyubi-output-mapping`; architecture; front-door and role-screen tests; web
typecheck, lint, vitest; Cypress `source-contract.cy.ts` (Mac mini).

## Result
- Contract: outbound `Contract`/`Line` reused (`direction = "in"`, additive, outbound files and digests unchanged); pins `level=name` → `part=name`; shape is an edge schema `[address]`. Edge schemas (data): opcua-tree, company-tags, iec-81346; sparkplug-paths v2 gains in-only levels. Limits `[source]` in config/output-mapping.toml.
- Proposal: `propose_for` (one home, real box and simulator) from the card's edge schema, the Tags pattern, confirmed places, naming/document guesses; signed by digest through setup review/apply (existing policy, no second signer); kept at `<state>/source-contracts/<source>.json`.
- Drift: a closed (tree) level places only confirmed names; new level or renamed device waits "contract broken: ..." for that tag alone; Tags placing leaves it out; Decisions lists the source.
- API: look `source_contracts` (verdict, rows by group with example, decided, broken page), edits `source_contract_line` / `source_contract_proposal{digest}`; web types, decoder, client, Decisions entry.
- Tests: output-mapping 24 (Sparkplug births, OPC UA, IEC 81346, upgrade keeps every placement, messy names, hostile names and contracts, 200k load, screen round); front-door simulator 2 (ports walk); role-screen real-box upgrade + held tags; collector record; engine-api web contract; vitest decode + Decisions.
- Screen (after merging main-work/output-mapping): SourceMap.tsx with the output map's parts; rows per central part grouped by central group, the source field left; undecided lines tinted with why; picker inline (a fed row changes the part its field fills, an empty row takes an unread field), one `source_contract_line` each; Sign = `source_contract_proposal{digest}`; the waiting page beside the map. Tests: vitest SourceMap 3; Cypress `source-contract.cy.ts` walked with Playwright on the simulator; docs/designs/v27/site-source-map.built-*.png (1280/1366, light/dark, signed with picker and proposal).
- What came in: look `source_came_in` (newest record of each name as received: value, unit, quality, time; `[source] came_in` = 20), names in pieces by `Inbound::segments` (signed contract, else proposal); aperture tab beside the map marks the part the selected line reads. Tests: output-mapping (segments, hostile names), front door, role-screen real box, vitest, Cypress.
- One-pick move: `source_contract_lines` (SetupEdit, additive in kyubi-engine-api) = `SourceEdit::Lines`, both lines reviewed and applied as one version; half a move, nothing or > max_lines refused whole. Picker offers "Take it from ... instead". Tests: library, simulator ports, vitest, Cypress.
- Output map faults (steps 1-3, 6-7 of the fix list): see the output-mapping lane. Playwright walks of output-contract.cy.ts and source-contract.cy.ts on the simulator pass; built-*.png refreshed (site-out-map, -arrived, site-source-map, -move).
- Not done: simulator does not hold broken tags on its own Tags placing; one shape per source (other depths wait); openMAINT REST writer moved to the HTTP core lane.
- Contract crates: none touched. kyubi-core: not touched. Awaits Mac mini: `tools/affected.py`, Cypress runs.
