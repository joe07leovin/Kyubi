# Lane: Codex cloud
Branch: `lane/codex-cloud-batch-1`

## Batch 1 — databases out (WANT 2a3a7)
Status: BUILT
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
1. PostgreSQL: shared transactional sink + native driver; PostgreSQL 16 ordinary-table and TimescaleDB ordinary-table shapes, loopback protocol simulator, pinned postgres:16.4 smoke, tutorial. Four local checks and real-server exact readback/replay PASS.
2. MySQL: native MySQL 8.4 driver, InnoDB transaction and binary composite replay key, loopback simulator, pinned mysql:8.4.3 smoke, tutorial. Four local checks and real-server exact readback/replay PASS.
3. SQL Server: TDS driver, serializable key-range insertion and exact replay check, 2022/16.x metadata, loopback simulator, pinned 2022-CU16-ubuntu-22.04 smoke, tutorial. Four local checks PASS; real-server image pull denied (Forbidden).
4. InfluxDB: v2 HTTP line protocol, stable point identity and exact evidence; infinite-retention bucket required, no invented peer release. Loopback, pinned influxdb:2.7.11 smoke, tutorial. Four local checks and real-server exact readback/replay PASS.
5. Webhook: serial HTTP POST, stable Idempotency-Key, 2xx confirmation only, verified TLS/no redirects; receiver must durably deduplicate. Loopback and tutorial. Four local checks PASS. Reuses HTTP transport helpers with InfluxDB.
Validation: build preflight, cargo fmt --check, scoped all-targets Clippy -D warnings PASS; 24 targeted tests PASS (including four shared SQL transaction tests). Five loopback tutorial probes PASS. Three real-server probes independently observed exactly three unchanged records after reconnect/replay. New dependencies audited: permissive licences, no GPL-family code. One commit per adapter, no engine changes.
Could not run here:
- All five unchanged installed_sink_shared_contract tests fail before delivery at kyubi-sink-process/src/conformance.rs:256: UnsafeStorage, filesystem overlay. They remain unchanged and enabled; final targeted run explicitly filtered those five after the full scoped attempt established the blocker.
- PostgreSQL short/deep normal CLI smoke builds successfully but fails while opening mapping-history on overlay. Other CLI smoke runs are not claimed; their declarations/images validate. Full WAL/outage/replica smoke requires trusted local storage on the reviewer machine.
- SQL Server real-server pull returned Forbidden for mcr.microsoft.com/mssql/server:2022-CU16-ubuntu-22.04. Simulator handshake, version refusal, replay, missing/lost acknowledgement checks pass.
- GitHub API read returned Forbidden. Branch push/PR outcome is reported in the setup chat; no merge or main push is authorized.

## Review
