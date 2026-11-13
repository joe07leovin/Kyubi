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
Status: BUILT
Branch: `lane/codex-cloud-batch-3`, made from origin/main (it needs nothing from batches 1-2).
Shared adapter support: `crates/kyubi-plant-source` for lifecycle, budgets and fixture composition; all protocol codecs stay in their packages.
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
1. SNMP — BUILT: clean-room v2c GET/GETNEXT, bounded subtree Browse and native types; correlated replies and explicit poll errors. v3/authPriv is not implemented. Loopback plus pinned snmpd native-process probes pass; README/tutorial and two smoke cases included.
2. MTConnect — BUILT: probe/current/sample for XML schema 2.0/2.2, discovered DataItem points, original timestamps/attributes and explicit instance/sequence loss. Loopback plus pinned official agent native-process probes pass; README/tutorial and two smoke cases included. Structured DataSets/Tables and assets are not implemented.
3. BACnet/IP — BUILT: unicast Who-Is/I-Am, unsegmented ReadProperty/ReadPropertyMultiple, Object_List Browse, native primitive bytes/status flags. Loopback process probe passes. COV, routing/BBMD, segmentation and writes are not implemented. No verified permissive external simulator image selected; loopback-only smoke, README/tutorial included.
4. DNP3 — BUILT: checked TCP link CRC/transport framing, class-0 integrity and class-1/2/3 event reads, native flags/time, overflow loss and catalog Browse. Loopback process probe verifies receipt confirmation only on the following Read after a batch drains; no alarm acknowledgement/control. Stable event payloads may repeat after a crash, never skips under the retaining-peer/next-Read policy. Contract gap (rule 4): the source contract has no "sealed through" acknowledgement, so next-Read receipt confirmation cannot guarantee durable consumption/exactly-once. No engine changes. Relative-time objects and application fragmentation fail explicitly. No verified permissive external simulator image selected; loopback-only smoke, README/tutorial included.
5. Mitsubishi MC — BUILT: clean-room SLMP 3E binary TCP 0401 D-word/M-bit reads, validated route/length/end code and declared-point Browse. Loopback process probe passes; no fabricated time/quality, writes or control. Loopback-only smoke, README/tutorial included.
Checks: scoped format check and all-target clippy with -D warnings pass. Nineteen tests pass (fourteen codec checks and five independent native-process probes), including bad replies, sequence/overflow loss and deferred DNP3 receipts. Both digest-pinned real-server native probes pass separately. Python syntax and seven smoke/image declarations validate. Shared lifecycle/budgets/transport live once in kyubi-plant-source; installed qualification uses the existing kyubi-source-process helper; codecs remain in their packages.
Could not run here: all five `installed_shared_source_contract` tests reach the unchanged reference WAL and fail at `Open(UnsafeStorage { filesystem: "overlay", ... })` before qualification can execute. They remain enabled. Full installed host smoke paths likewise require WAL-approved storage and were not run; the two real-server checks above exercise the native exchange, not durable host smoke. No check or storage guard was weakened.

## Review

### Review fixes — Batch 3 (2026-11-13)
1. All five source tests use the same portable `kyubi_source_process::conformance::qualify_smoke` helper as Batch 2. Simulator arguments use ordinary repository paths, not canonical Windows verbatim paths mixed with forward slashes. Every installed package now resolves, opens and Browses through the existing installed factory before the reference WAL is attempted. Windows execution remains required; this Linux environment cannot certify a Windows pass.
2. Deleted kyubi-plant-source/src/qualification.rs and its fixture-only feature/dependencies. There is one installer/factory/WAL qualification path in kyubi-source-process, with explicit case-owned transient credentials; the same helper changes were cherry-picked from Batch 2 without a merge. No production engine behavior changed.
3. Both SNMP cases supply KYUBI_SNMP_COMMUNITY as public fixture data. The smoke runner passes case credentials to installation/collection and the shared qualification cases. Its installed factory accepts only explicitly supplied fixture values instead of trying to resolve ambient user credentials. The enabled SNMP installed test now passes resolution/open/Browse and reaches the unchanged WAL storage guard, rather than failing package resolution. Both pinned snmpd and official MTConnect agent native probes pass without hand exports, including Browse and actual native reads. Real-probe lifecycle uses the declared prepare/cleanup commands and removes only its owned containers.
Validation: 19 codec/wire tests pass; scoped all-target clippy -D warnings, fmt --check, Python syntax, seven image/case declarations and declared credential references pass. All five enabled installed shared contract tests fail only at kyubi-source-process/src/conformance/installed.rs:93 with UnsafeStorage(filesystem="overlay"), after their positive installed preflight. Full SNMP short/deep durable host smoke still cannot run on this storage; no PASS is claimed for that or for Windows. The shared storage guard and conformance exercise are unchanged. Real equipment behavior remains outside these fixture checks.
