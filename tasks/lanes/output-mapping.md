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
| Step | Commit | What | Proof |
|---|---|---|---|
| library | 2315bd72 | crate kyubi-output-mapping; 8 edge schemas; `[target]` on 9 cards | 13 crate tests |
| hosts, sign, screens | c46437fd..084d8bed | contract checked before every batch; fit at sign; map screen | contract_gate 2; role-screen; vitest |
| write from lines | cf3a52b4 | additive `Capability::Mapped` + lines on Deliver; one renderer for SQL family, webhook, Influx; MQTT JSON keys | per-family tests: a changed line changes columns, payload key, Influx line, MQTT key |
| what arrived | 97c783ab | additive `Capability::Arrived`; SQL read-back query per profile; webhook/Influx keep bounded copies; MQTT/Kafka refuse plainly; look `output_arrived` (50, hard bound, paged); panel read on request | SQL pages; copies bounded; vitest |
| decisions | 69a6eb04 | a proposed contract change waits in Decisions (Outputs) and in the rail count | vitest |
| real Postgres | 5045e8d4 | dropped mapped column pauses only that output, resumes 3→6 with every row; a line adds and writes its column; simulator applies contract edits | contract_walk 2 (ignored; installed PostgreSQL 16) |
| readable names (step 6) | (this) | contract `table` lines from the SQL edge schemas (assets_current, parts_history, points_ids, flows_*); suffix + reason only on a same-database clash; rename = `contract_table` edit (review→apply→seal), sink renames from the previous/own name (`rename_table` per profile, never a drop); unsigned outputs keep their names; names checked by settings `[names]` and per profile (`identifier_bytes`, `reserved_words`); context tables now made at the first snapshot, not at open | library 4, sql-sink named_tables 4, front door 1, real Postgres `names_walk` (rows kept, 3→5, restart, second contract) |
| history FKs (port of sql-foreign-keys, not merged) | (this) | `<entity>.ids` lines → identity tables + FKs on history tables, added to populated tables without checking old rows, own ids backfilled, breaking rows counted and reported in What arrived (kept), else validated; SQL Server leaves NVARCHAR references out | real Postgres: 5 FKs, enforced, `parts_history>assets_ids` unvalidated with the kept row |
| awaits Mac mini | – | MySQL/SQL Server `names_walk` (`--ignored`, KYUBI_TEST_MYSQL / KYUBI_TEST_SQLSERVER); MySQL reference FKs may need matching charsets (not run here) | – |
| not done | – | Kafka writes sealed evidence bytes (its preview shows them by size and first bytes); Sparkplug not sent lines; openMAINT REST writer moved to the HTTP core lane | – |
| map screen (v27 site-out-map) | (this) | own page Site › Out › output; target-side sentences grouped by the edge schema's `[[object]]`s, guess reasons (`guess`) tinted, examples only from Will send; inline picker in an aperture (tokens `--aperture-*`); verdict/Not sent from the engine's fit of the unsigned lines; Sign = `contract_lines` (one version); table rename in place with clash reason; parts Aperture, MapGroup, MapRow, InlinePicker, PayloadPreview in the inventory | vitest OutputMap 6; Playwright walk of output-contract.cy.ts on the simulator; built-*.png 1280/1366 light/dark |
| Will send | (this) | additive `Capability::Preview` + `Operation::Preview`/`Outcome::Previewed` (adapter-contract, unavoidable); host `Host::preview` renders the newest readings (`[preview] records/items`) under unsigned lines, nothing sent, secrets masked in the sink server; pieces per line from the delivering renderer (kyubi-sink-process `preview`): SQL family (planned readings row), webhook, Influx, MQTT JSON; look `output_preview` | sink masked+bounded 1; mapped pieces in 3 shapes 1; role-screen preview/lines 1; simulator 3 |
| faults fixed (on main-work/source-mapping) | b674c063..(step 7) | SQL Will send renders the context sealed last through the delivering statements: every table (ids, history, current, register, readable names), one item per table and kind, values in place; a preview over the package's answer budget keeps what fits and counts the rest. Kafka (one `records()` encoder) and Sparkplug (face+encoder on a copy, no seq spent) preview without sending. What arrived pages Older/Newer by the engine's cursor. A row's example only ever from its own part (a tried choice no longer stands beside the row; SQL column marked by the line whose part it carries). Simulator: one guess, readable names, times near now | sql-sink 2, sink-process server 1, mqtt 2, kafka 1 (mock cluster), front door 3, vitest OutputMap 8; Playwright walk of output-contract.cy.ts |
| awaits Mac mini | – | `python3 tools/affected.py` and the Cypress walk `output-contract.cy.ts` (Cypress cannot download here) | – |
