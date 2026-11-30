# Query InfluxDB readings

Like a logbook where every line is stamped with the page it was copied from: each sealed record
becomes one InfluxDB point, and the point carries the record's log, position and hash, so the
original can always be found and a record sent twice lands on the same point. The output writes in
the format its `format` setting names (InfluxDB row, version 3): readings go to `readings`, gaps
to `gaps`, plant-model sets to `context_sets`. A successful HTTP write is the confirmation; a
failed or redirected request is not.

## Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query
check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-influxdb
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-influxdb
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/readable_probe.py native-influxdb
```

Expect `PASS native-influxdb/short` and `PASS native-influxdb/deep`. The query check owns a pinned
Docker server, delivers three readings twice, runs the query below, then removes its container.
It prints `PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3
readable rows`, then the three readings, for example `READABLE|temperature|i64|21`.

```flux
from(bucket:"evidence")
  |> range(start: 2023-11-14T22:13:20Z, stop: 2023-11-14T22:13:21Z)
  |> filter(fn: (r) => r._measurement == "readings")
  |> pivot(rowKey:["_time","kyubi-log-genesis","kyubi-position"], columnKey:["_field"], valueColumn:"_value")
  |> filter(fn: (r) => r.point == "temperature")
```

The value is in the field of its kind (`value_i64` here; a float is in `value_f64`); `value_kind`
says which. `kyubi-hash` is the sealed record's hash.

## When something goes wrong

- An unreachable server, rejected token or unconfirmed write keeps the records pending; fix the
  endpoint or the token's bucket write access and they are sent from where they stopped.
- A reading whose point name ends in a backslash or holds a line break cannot be a line protocol
  tag: it is refused, set aside with that reason, and the next records go on.
- A NaN or infinite value has no line protocol form: the point is written without a value field
  and "Will send" shows `no value for value_f64`.
- An output saved before this version is carried onto `format = influx-row@3` once, recorded as
  an upgrade; its old `kyubi_readings` and `kyubi_evidence` points stay in the bucket untouched.
