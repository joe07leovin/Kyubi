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

## Batch 2 — three more ways in (owner decision 2026-11-13: ten in, ten out)
Status: WAITING (starts when batch 1 is BUILT; branch `lane/codex-cloud-batch-2`)
All three are sources on the source contract, polled. Every poll that fails is reported as
loss; a row or line is read once (keep the position the way the templates do); values keep
the time the far side gives them where it gives one. Read-only: never write to the far side.
A batch of three, not five, to reach the round number.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | SQL polling in (PostgreSQL, MySQL, SQL Server; reuse the batch 1 drivers and shared crate) | `native-sql-in` | the batch 1 images |
| 2 | REST poll in (HTTP GET, JSON, one value per declared path) | `native-rest-in` | none; loopback only |
| 3 | CSV files in (a watched folder, one row per reading, a file is read once) | `native-csv-in` | none; a temp folder |

## Batch 2 Result
1.
2.
3.
Could not run here:

## Batch 3 — plant protocols in (WANT "Target, In, plant"; owner decision 2026-11-13)
Status: BRIEF
Branch: `lane/codex-cloud-batch-3`, made from origin/main (it needs nothing from batches 1-2).
Five sources on the source contract, each a copy of `template-source`. Read-only: never write,
command, acknowledge an alarm or change a device. Polled ones report every failed poll as loss;
event ones report a lost session as loss. Keep the device's own time and quality where the
protocol carries them. Points and Browse through Setup where the protocol can list them.
Clean-room: written from the public specification or openly published descriptions; no GPL /
LGPL code or dependency, no vendor SDK. State in each README which document it follows and
which parts of the protocol are NOT implemented. Version labels: only what the code speaks.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | SNMP poll in (v2c; v3 authPriv if it fits, else say not implemented) | `native-snmp` | a pinned snmpd image |
| 2 | MTConnect in (HTTP agent: probe, current, sample with sequence gaps as loss) | `native-mtconnect` | a pinned MTConnect agent image |
| 3 | BACnet/IP in (Who-Is / I-Am, ReadProperty, ReadPropertyMultiple; COV optional) | `native-bacnet` | a pinned permissive-licence simulator image, else loopback only |
| 4 | DNP3 in (outstation polling over TCP: integrity and event polls, time and flags kept) | `native-dnp3` | a pinned permissive-licence outstation simulator, else loopback only |
| 5 | Mitsubishi MC protocol in (SLMP 3E binary over TCP, device memory words and bits) | `native-melsec-mc` | none; loopback only |

## Batch 3 Result
1.
2.
3.
4.
5.
Could not run here:

## Review
