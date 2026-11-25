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
