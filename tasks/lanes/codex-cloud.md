# Lane: Codex cloud
Branch: `lane/codex-cloud-batch-1`

## Batch 1 — databases out (WANT 2a3a7)
Status: BRIEF
All five are destinations on the sink contract. One row per sealed record; per-key order kept;
a record counts as sent only after the database confirms the commit; a resend after a restart
must not create a second row (use the log identity and position as the key).
Shared crate allowed: `crates/kyubi-sql-sink` for what the three SQL packages share (batching,
the idempotent key, table set-up); the SQL dialect and driver stay in each package.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | PostgreSQL (TimescaleDB as a declared shape) | `native-postgres` | `postgres`, exact tag |
| 2 | MySQL | `native-mysql` | `mysql`, exact tag |
| 3 | SQL Server | `native-sqlserver` | `mcr.microsoft.com/mssql/server`, exact tag |
| 4 | InfluxDB (line protocol over HTTP, v2 API) | `native-influxdb` | `influxdb`, exact tag |
| 5 | REST / webhook (HTTP POST, 2xx = confirmed) | `native-webhook` | none; loopback only |

## Result
1.
2.
3.
4.
5.
Could not run here:

## Review
