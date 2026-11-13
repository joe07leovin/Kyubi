# Query InfluxDB readings

Like a time-indexed notebook with an original receipt attached, this destination keeps exact evidence and a readable view. The adapter writes the v2 HTTP line protocol to an infinite-retention bucket. `kyubi_evidence` retains the sealed bytes; `kyubi_readings` has typed fields and the same log/position tags. Both points use native source time in milliseconds, or the explicit host observation time if the record has no source clock; timeless non-readings use zero. Replay uses the same tags and timestamp, so no second point is created. A successful HTTP write is the confirmation; a failed or redirected request is not.

## Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-influxdb
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-influxdb
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/readable_probe.py native-influxdb
```

Use your installed Python executable if its path differs. The smoke case supplies only its own public fixture credentials; no variables need to be exported. Expect `PASS native-influxdb/short` and `PASS native-influxdb/deep`. The query check owns a pinned Docker server, initializes its fixture credentials from smoke.toml, delivers three deterministic readings twice, runs the query, then removes its own container.

The plain query used against the sample is:

```flux
from(bucket:"evidence")
  |> range(start: 2023-11-14T22:13:20Z, stop: 2023-11-14T22:13:21Z)
  |> filter(fn: (r) => r._measurement == "kyubi_readings")
  |> pivot(rowKey:["_time","log","position"], columnKey:["_field"], valueColumn:"_value")
  |> filter(fn: (r) => r.point == "temperature")
```

The query check returns temperature values 21, 22 and 23 with distinct evidence positions. It prints `PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3 readable rows`. Log and position identify the exact original bytes. `readable-evidence-v2` is the default declared shape; prior evidence shapes remain declared.

Source time stays NULL when absent; observation time is a separate field. Asset, semantic kind, measure, unit and sort are not fields in the delivered raw record, so this adapter does not invent them. Record-kind codes remain available. Unsupported/nonfinite/opaque scalar bytes remain in text/hex and in exact evidence, rather than fabricated numeric values.

## When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The token needs bucket write access; the demonstration query token also needs read access. The bucket must retain the original evidence indefinitely. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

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
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-influxdb --real
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-influxdb --real --layout crates/kyubi-sql-sink/layouts/renamed.toml --query connectors/native-influxdb/renamed-query.toml
```

Expect `PASS: point/time query returns three typed readings; replay keeps three logical rows`
and values 21, 22, 23 for each layout. Both runs use fresh owned servers, so they
compare schemas without rewriting any previously stored data.

The renamed query selects the same values using its new measurement/field names:

```flux
from(bucket:"evidence")
  |> range(start:2023-11-14T22:13:20Z, stop:2023-11-14T22:13:21Z)
  |> filter(fn:(r)=>r._measurement=="site_samples")
  |> pivot(rowKey:["_time","journal","ordinal"], columnKey:["_field"], valueColumn:"_value")
  |> filter(fn:(r)=>r.sensor=="temperature")
  |> keep(columns:["_time","sensor","reading","journal","ordinal"])
```

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.
