# Query PostgreSQL readings

Like a filing cabinet with an index beside each original receipt, this destination keeps exact evidence and a readable view. The adapter uses PostgreSQL 16 transactions. It creates `kyubi_evidence` and `kyubi_evidence_readings` by default. Both rows commit together; an identical replay inserts neither twice. TimescaleDB is supported as an ordinary-table shape; this does not create a hypertable.

## Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-postgres
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-postgres
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/readable_probe.py native-postgres
```

Use your installed Python executable if its path differs. The smoke case supplies only its own public fixture credentials; no variables need to be exported. Expect `PASS native-postgres/short` and `PASS native-postgres/deep`. The query check owns a pinned Docker server, initializes its fixture credentials from smoke.toml, delivers three deterministic readings twice, runs the query, then removes its own container.

The plain query used against the sample is:

```sql
SELECT point, source_time_ms, value_i64, quality, log_id, position
FROM kyubi_evidence_readings
WHERE point='temperature' AND source_time_ms BETWEEN 1700000000000 AND 1700000001000
ORDER BY source_time_ms;
```

The query check returns temperature values 21, 22 and 23 with distinct evidence positions. It prints `PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3 readable rows`. Log and position identify the exact original bytes. `readable-evidence-v2` is the default declared shape; prior evidence shapes remain declared.

Source time stays NULL when absent; observation time is a separate field. Asset, semantic kind, measure, unit and sort are not fields in the delivered raw record, so this adapter does not invent them. Record-kind codes remain available. Unsupported/nonfinite/opaque scalar bytes remain in text/hex and in exact evidence, rather than fabricated numeric values.

## When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The database user needs create-table, insert and select permissions in the reviewed database. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

## Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. The same file changes webhook JSON and
Influx fields/tags; see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
A missing reference, duplicate column or unknown field is refused with its cause.
Use a new table for a changed schema; existing rows are never migrated or rewritten.

Using the same `$python` and checkout as above, this runs the same three sealed
readings twice, reconnects, and checks the selected layout's query. Its public
fixture credentials are automatic:

```powershell
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-postgres --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-postgres --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-postgres/renamed-query.toml
```

Expect `PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23 for each layout. Both runs use fresh owned servers, so they
compare schemas without rewriting any previously stored data.

The renamed layout's plain query returns those same three readings:

```sql
SELECT sensor, at_utc, reading, journal, ordinal
FROM site_samples
WHERE sensor='temperature'
  AND at_utc BETWEEN '2023-11-14 22:13:20' AND '2023-11-14 22:13:21'
ORDER BY at_utc;
```

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.

---

## Query MySQL readings

Like a ledger with searchable columns beside each original receipt, this destination keeps exact evidence and a readable view. The adapter uses MySQL 8.4 InnoDB transactions and a binary evidence key. The default tables are `kyubi_evidence` and `kyubi_evidence_readings`. The companion includes separate signed, exact unsigned DECIMAL(20,0), floating, boolean and text columns. The session disables backslash string escaping; configuration table names are validated.

### Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-mysql
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-mysql
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/readable_probe.py native-mysql
```

Use your installed Python executable if its path differs. The smoke case supplies only its own public fixture credentials; no variables need to be exported. Expect `PASS native-mysql/short` and `PASS native-mysql/deep`. The query check owns a pinned Docker server, initializes its fixture credentials from smoke.toml, delivers three deterministic readings twice, runs the query, then removes its own container.

The plain query used against the sample is:

```sql
SELECT point, source_time_ms, value_i64, quality, log_id, position
FROM kyubi_evidence_readings
WHERE point='temperature' AND source_time_ms BETWEEN 1700000000000 AND 1700000001000
ORDER BY source_time_ms;
```

The query check returns temperature values 21, 22 and 23 with distinct evidence positions. It prints `PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3 readable rows`. Log and position identify the exact original bytes. `readable-evidence-v2` is the default declared shape; prior evidence shapes remain declared.

Source time stays NULL when absent; observation time is a separate field. Asset, semantic kind, measure, unit and sort are not fields in the delivered raw record, so this adapter does not invent them. Record-kind codes remain available. Unsupported/nonfinite/opaque scalar bytes remain in text/hex and in exact evidence, rather than fabricated numeric values.

### When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The database user needs create-table, insert and select permissions; tables must use transactional InnoDB. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

### Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. The same file changes webhook JSON and
Influx fields/tags; see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
A missing reference, duplicate column or unknown field is refused with its cause.
Use a new table for a changed schema; existing rows are never migrated or rewritten.

Using the same `$python` and checkout as above, this runs the same three sealed
readings twice, reconnects, and checks the selected layout's query. Its public
fixture credentials are automatic:

```powershell
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-mysql --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-mysql --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-mysql/renamed-query.toml
```

Expect `PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23 for each layout. Both runs use fresh owned servers, so they
compare schemas without rewriting any previously stored data.

The renamed layout's plain query returns those same three readings:

```sql
SELECT sensor, at_utc, reading, journal, ordinal
FROM site_samples
WHERE sensor='temperature'
  AND at_utc BETWEEN '2023-11-14 22:13:20' AND '2023-11-14 22:13:21'
ORDER BY at_utc;
```

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.


---

## Query MariaDB readings

Like an index beside original receipts, this destination keeps queryable readings
beside the exact sealed bytes. It is a data profile of the existing MySQL
sink. See [profile details](../../connectors/native-mariadb/README.md) for durability,
replay, nullable field choices, public dialect references and licence notes.

### Try it

In Windows PowerShell at the checkout, with Python 3.11+ and Docker Desktop running
Linux containers (use your installed Python path):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-mysql
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-mariadb
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-mariadb
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-mariadb --real
```

The loopback check prints `PASS: 3 exact remote rows after reconnect/replay`.
The smoke run prints PASS for short/deep on supported WAL storage; it requires no
hand-set variables. The real check owns the pinned `11.4.4` server, supplies its
fixture credentials automatically, sends the same three deterministic readings
twice, independently reads evidence and checks the query below. It prints
`PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23, at source times 1700000000001, 1700000000002,
1700000000003. Each result has its original log and distinct position 1, 2, 3.
Only the probe's uniquely labelled container is removed afterwards.

### When something goes wrong

An unsupported reported version is refused before table writes. A refused login,
schema permission, timeout, conflicting evidence or missing commit/response/readback
keeps delivery unconfirmed: fix the cause and retry. SQL users need create, insert
and select permissions, and MariaDB must be configured for the durability stated
in the profile. A WAL `UnsafeStorage` failure requires supported storage; do not
bypass that guard. Smoke failures retain their evidence directory. Source time stays
NULL when absent; missing semantic context is not invented.

Run this plain query against the sample destination to retrieve one point over its
time range (the probe checks three rows):

```sql
SELECT point, source_time_ms, value_i64, quality, log_id, position
FROM kyubi_evidence_readings
WHERE point='temperature'
  AND source_time_ms BETWEEN 1700000000000 AND 1700000001000
ORDER BY source_time_ms;
```

### Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. The same file changes webhook JSON and
Influx fields/tags; see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
A missing reference, duplicate column or unknown field is refused with its cause.
Use a new table for a changed schema; existing rows are never migrated or rewritten.

Using the same `$python` and checkout as above, this runs the same three sealed
readings twice, reconnects, and checks the selected layout's query. Its public
fixture credentials are automatic:

```powershell
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-mariadb --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-mariadb --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-mariadb/renamed-query.toml
```

Expect `PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23 for each layout. Both runs use fresh owned servers, so they
compare schemas without rewriting any previously stored data.

The renamed layout's plain query returns those same three readings:

```sql
SELECT sensor, at_utc, reading, journal, ordinal
FROM site_samples
WHERE sensor='temperature'
  AND at_utc BETWEEN '2023-11-14 22:13:20' AND '2023-11-14 22:13:21'
ORDER BY at_utc;
```

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.


---

## Query SQL Server readings

Like a register with a searchable index beside the original receipts, this destination keeps exact evidence and a readable view. The adapter uses SQL Server 2022 TDS transactions, XACT_ABORT and key-range locking to preserve the evidence key under replay. Readable strings use Unicode columns/literals. The fixture initializes a disposable Developer-edition database; sqlcmd uses `-y 0` without the incompatible `-h -1` option.

### Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-sqlserver
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-sqlserver
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/readable_probe.py native-sqlserver
```

Use your installed Python executable if its path differs. The smoke case supplies only its own public fixture credentials; no variables need to be exported. Expect `PASS native-sqlserver/short` and `PASS native-sqlserver/deep`. The query check owns a pinned Docker server, initializes its fixture credentials from smoke.toml, delivers three deterministic readings twice, runs the query, then removes its own container.

The plain query used against the sample is:

```sql
SELECT point, source_time_ms, value_i64, quality, log_id, position
FROM kyubi.dbo.kyubi_evidence_readings
WHERE point=N'temperature' AND source_time_ms BETWEEN 1700000000000 AND 1700000001000
ORDER BY source_time_ms;
```

The query check returns temperature values 21, 22 and 23 with distinct evidence positions. It prints `PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3 readable rows`. Log and position identify the exact original bytes. `readable-evidence-v2` is the default declared shape; prior evidence shapes remain declared.

Source time stays NULL when absent; observation time is a separate field. Asset, semantic kind, measure, unit and sort are not fields in the delivered raw record, so this adapter does not invent them. Record-kind codes remain available. Unsupported/nonfinite/opaque scalar bytes remain in text/hex and in exact evidence, rather than fabricated numeric values.

### When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The database user needs create-table, insert and select permissions; TLS encryption is required outside the explicit plaintext fixture. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

### Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. The same file changes webhook JSON and
Influx fields/tags; see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
A missing reference, duplicate column or unknown field is refused with its cause.
Use a new table for a changed schema; existing rows are never migrated or rewritten.

Using the same `$python` and checkout as above, this runs the same three sealed
readings twice, reconnects, and checks the selected layout's query. Its public
fixture credentials are automatic:

```powershell
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-sqlserver --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-sqlserver --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-sqlserver/renamed-query.toml
```

Expect `PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23 for each layout. Both runs use fresh owned servers, so they
compare schemas without rewriting any previously stored data.
The pinned SQL Server image is required; this cloud could not pull its layers.

The renamed layout's plain query returns those same three readings:

```sql
SELECT sensor, at_utc, reading, journal, ordinal
FROM site_samples
WHERE sensor='temperature'
  AND at_utc BETWEEN '2023-11-14 22:13:20' AND '2023-11-14 22:13:21'
ORDER BY at_utc;
```

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.


---

## Query TimescaleDB readings

Like an index beside original receipts, this destination keeps queryable readings
beside the exact sealed bytes. It is a data profile of the existing PostgreSQL
sink. See [profile details](../../connectors/native-timescaledb/README.md) for durability,
replay, nullable field choices, public dialect references and licence notes.

### Try it

In Windows PowerShell at the checkout, with Python 3.11+ and Docker Desktop running
Linux containers (use your installed Python path):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-postgres
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-timescaledb
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-timescaledb
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-timescaledb --real
```

The loopback check prints `PASS: 3 exact remote rows after reconnect/replay`.
The smoke run prints PASS for short/deep on supported WAL storage; it requires no
hand-set variables. The real check owns the pinned `2.17.2-pg16` server, supplies its
fixture credentials automatically, sends the same three deterministic readings
twice, independently reads evidence and checks the query below. It prints
`PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23, at source times 1700000000001, 1700000000002,
1700000000003. Each result has its original log and distinct position 1, 2, 3.
Only the probe's uniquely labelled container is removed afterwards.

### When something goes wrong

An unsupported reported version is refused before table writes. A refused login,
schema permission, timeout, conflicting evidence or missing commit/response/readback
keeps delivery unconfirmed: fix the cause and retry. SQL users need create, insert
and select permissions, and TimescaleDB must be configured for the durability stated
in the profile. A WAL `UnsafeStorage` failure requires supported storage; do not
bypass that guard. Smoke failures retain their evidence directory. Source time stays
NULL when absent; missing semantic context is not invented.

Run this plain query against the sample destination to retrieve one point over its
time range (the probe checks three rows):

```sql
SELECT point, source_time_ms, value_i64, quality, log_id, position
FROM kyubi_evidence_readings
WHERE point='temperature'
  AND source_time_ms BETWEEN 1700000000000 AND 1700000001000
ORDER BY source_time_ms;
```

### Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. The same file changes webhook JSON and
Influx fields/tags; see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
A missing reference, duplicate column or unknown field is refused with its cause.
Use a new table for a changed schema; existing rows are never migrated or rewritten.

Using the same `$python` and checkout as above, this runs the same three sealed
readings twice, reconnects, and checks the selected layout's query. Its public
fixture credentials are automatic:

```powershell
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-timescaledb --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-timescaledb --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-timescaledb/renamed-query.toml
```

Expect `PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23 for each layout. Both runs use fresh owned servers, so they
compare schemas without rewriting any previously stored data.

The renamed layout's plain query returns those same three readings:

```sql
SELECT sensor, at_utc, reading, journal, ordinal
FROM site_samples
WHERE sensor='temperature'
  AND at_utc BETWEEN '2023-11-14 22:13:20' AND '2023-11-14 22:13:21'
ORDER BY at_utc;
```

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.
