# Query SQL Server readings

Like a register with a searchable index beside the original receipts, this destination keeps exact evidence and a readable view. The adapter uses SQL Server 2022 TDS transactions, XACT_ABORT and key-range locking to preserve the evidence key under replay. Readable strings use Unicode columns/literals. The fixture initializes a disposable Developer-edition database; sqlcmd uses `-y 0` without the incompatible `-h -1` option.

## Try it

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

## When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The database user needs create-table, insert and select permissions; TLS encryption is required outside the explicit plaintext fixture. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.
