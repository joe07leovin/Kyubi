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
4. Screen: waits for the map redesign (reviewer 2026-11-25). The API carries what the new
   design needs: a verdict, rows grouped by central object with an example value each, and
   which rows a person decided.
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
- Not done: source map screen waits for the map redesign (no Cypress walk, no screenshots); simulator does not hold broken tags on its own Tags placing; one shape per source (other depths wait).
- Contract crates: none touched. kyubi-core: not touched. Awaits Mac mini: `tools/affected.py`; web `tools/built.test.ts` needs web/dist (fails here without a build).
