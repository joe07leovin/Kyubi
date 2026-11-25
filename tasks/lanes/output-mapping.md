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
| 1–3 | 2315bd72 | crate kyubi-output-mapping; context/edge (8 edge schemas incl. openMAINT, Sparkplug in); `[target]`/`edge_schema` on 9 output cards | 13 unit/contract tests (per-card fit, drift dropped/changed column, pause only that output and resume in order, fake CMDBuild server, hostile mappings and packs, what arrived 50/bound, export refuses site words); architecture 58; role-screen card checks 8 |
| wording | ca39fe50 | set-up Schema step reads as "UNS output" / "How your UNS output looks" | web tsc; vitest 360 passed, 4 skipped |
| not built | – | sinks reading the mapping (byte-identical default), contract version on real batches, Gate in the sink host, Sign/Decisions wiring, front-door looks/edits, map screen, Cypress walk, screenshots | – |
| affected run | – | stopped: disk filled (16 GB free not enough for the full test build) | not valid |
