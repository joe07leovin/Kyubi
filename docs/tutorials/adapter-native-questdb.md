# Query QuestDB readings

Like an index beside original receipts, this destination keeps queryable readings
beside the exact sealed bytes. It is a data profile of the existing PostgreSQL wire
sink. See [profile details](../../connectors/native-questdb/README.md) for durability,
replay, nullable field choices, public dialect references and licence notes.

**May repeat:** the engine can contain physical or transient repeats after a crash; use the documented logical view/dedup keys. Unconfirmed batches stay pending and are replayed.

Exact integers and clocks are decimal text and booleans are text/NULL because the engine native types cannot preserve the full nullable range. The query casts the source clock for filtering.

## Try it

In Windows PowerShell at the checkout, with Python 3.11+ and Docker Desktop running
Linux containers (use your installed Python path):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-postgres
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-questdb
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-questdb
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-questdb --real
```

The loopback check prints `PASS: 3 exact remote rows after reconnect/replay`.
The smoke run prints PASS for short/deep on supported WAL storage; it requires no
hand-set variables. The real check owns the pinned `8.2.2` server, supplies its
fixture credentials automatically, sends the same three deterministic readings
twice, independently reads evidence and checks the query below. It prints
`PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23, at source times 1700000000001, 1700000000002,
1700000000003. Each result has its original log and distinct position 1, 2, 3.
Only the probe's uniquely labelled container is removed afterwards.

## When something goes wrong

An unsupported reported version is refused before table writes. A refused login,
schema permission, timeout, conflicting evidence or missing commit/response/readback
keeps delivery unconfirmed: fix the cause and retry. SQL users need create, insert
and select permissions, and QuestDB must be configured for the durability stated
in the profile. A WAL `UnsafeStorage` failure requires supported storage; do not
bypass that guard. Smoke failures retain their evidence directory. Source time stays
NULL when absent; missing semantic context is not invented.

Run this plain query against the sample destination to retrieve one point over its
time range (the probe checks three rows):

```sql
SELECT point, source_time_ms, value_i64, quality, log_id, position
FROM kyubi_evidence_readings
WHERE point='temperature'
  AND cast(source_time_ms AS LONG) BETWEEN 1700000000000 AND 1700000001000
ORDER BY cast(source_time_ms AS LONG);
```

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
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-questdb --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-questdb --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-questdb/renamed-query.toml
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

For a full mixed-record batch, run the same real-server probe with
`--batch-records 256`. Expect `256 exact remote rows after reconnect/replay`.
This does not replace short/deep host smoke: the earlier laptop deadline failure
remains unresolved until that path passes on trusted local storage.
