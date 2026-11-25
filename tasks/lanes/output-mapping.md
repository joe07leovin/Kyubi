# Output fit and mapping

Branch: main-work/output-mapping. Spec: docs/designs/output-mapping.md (with the architect's answers).
Never push to main.

## Why
An output gets whatever its layout code sends; nobody can see whether the model fits it, change
what goes where, or notice when the target changed. The mapping becomes the contract.

## Build (each step pushed)
1. Central schema (fixed file) and the edge-schema library (context/edge/, pack data).
2. Output cards declare `edge_schema` and `[target]` (Postgres, Timescale, MySQL, MariaDB,
   SQL Server, MQTT, webhook, Kafka, Influx); Sparkplug in names its inbound edge schema.
3. Contract: propose (both sides), check (hostile input), review, apply (stale refused), digest,
   `output@version` on each batch; discovery (information_schema, REST catalog, JSON schema);
   drift and the per-output gate; fit; what arrived; schema-only export.
4. Hosts, front door, screens, Cypress walk, screenshots.

## Check
Unit and contract tests in kyubi-output-mapping; architecture; card checks in kyubi-role-screen;
`python3 tools/affected.py`.

## Result
| Step | Commit | What | Tests |
|---|---|---|---|
| answers | 5a6875d8 | the architect's 5 answers in the design | doc |
| 1–3 | 2315bd72 | crate kyubi-output-mapping; context/edge (8 edge schemas); `[target]`/`edge_schema` on 9 output cards | 13 crate tests; architecture 58 |
| wording | ca39fe50 | set-up Schema step reads as "How your UNS output looks" | web tsc; vitest |
| hosts | c46437fd | sink contract (additive, recorded why): `Describe { only }`/`Described`, `Deliver.contract`, `Capability::Describe`; host `ContractCheck` before every batch, `Paused` holds only that output, bookmark kept; collector loads `<state>/kokonoe/output-contracts/<output>.json`; SQL packages describe from their own catalog | contract_gate 2, sql describe 1, collector 2; sink-process, sql-sink pass |
| sign | d6ee8994 | fit check at Check and sign: can't take it refuses, loses signs with the loss recorded, contract kept for the host | output_fit 3; role-screen 107 |
| front door | 8f4ea5ed | look `output_contracts` (map, lines, fit, proposal after model growth, pause); set-up edits `contract_line`, `contract_proposal` through review → apply, stale refused, next version | role-screen contract test; web contract sample |
| screens | ebfea2fd | Site › Out: two-column map with lines, fit and pause as tints, change a line, sign a proposal | vitest 371 passed, 4 skipped |
| walk, shots | this commit | Cypress `output-contract.cy.ts` (compiles and lints here); `site-out-contract.built` light and dark, 1280x720 and 1366x768 | Cypress not run here |
| not built | – | packages write from the mapping lines (layout code still shapes rows); "What arrived" (needs a package read-back); Decisions entry for a proposal (shown on the output); real-Postgres drop-a-column walk; the simulator does not apply contract edits | – |
| affected run | – | not run: the full test build needs more than the 16 GB free here; workspace clippy, architecture and changed crates' tests instead | see commits |
