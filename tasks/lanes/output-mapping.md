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
| not done | – | Kafka writes sealed evidence bytes (architecture keeps the readable projection out); Sparkplug not sent lines; openMAINT REST profile (no generic card/relation writer yet); readable SQL names (own lane) | – |
| awaits Mac mini | – | `python3 tools/affected.py` and the Cypress walk `output-contract.cy.ts` | – |
