# Query PostgreSQL readings

Like a filing cabinet with an index beside each original receipt, this destination keeps the exact evidence of every record and, beside it, the rows its format writes: readings, gaps and context sets, each in its own table. The adapter uses PostgreSQL 16 transactions. It creates `kyubi_evidence`, `kyubi_evidence_readings_v6`, `kyubi_evidence_gaps_v6`, `kyubi_evidence_context_sets_v6` and `kyubi_evidence_labels_v6` by default. Both rows commit together; an identical replay inserts neither twice. TimescaleDB is supported as an ordinary-table shape; this does not create a hypertable.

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
FROM kyubi_evidence_readings_v6
WHERE point='temperature' AND source_time_ms BETWEEN 1700000000000 AND 1700000001000
ORDER BY source_time_ms;
```

The query check returns temperature values 21, 22 and 23 with distinct evidence positions. It prints `PASS: one point over a time range returns typed values; replay keeps 3 evidence and 3 readable rows`. Log and position identify the exact original bytes. The setup's `format` is `readable-row@6`: the `_v6` in each table's name is the format's version, so a later version writes new tables and leaves these, and every row in them, as they are; a saved version 4 `format` is carried to version 5 once, and the version 4 tables keep their rows. Each reading row holds its measure (`measure_concept`, `measure_label`, `measure_label_source`), and each label once in `kyubi_evidence_labels_v6`, numbered and dated when it took effect. A record kind the format does not send (a check result, a settings change) keeps only its evidence; "Will send" shows it with why. A saved `payload_shape` or `layout` from an earlier version is carried over once, as a recorded upgrade.

Source time stays NULL when absent; observation time is a separate field. Asset, semantic kind, measure, unit and sort are not fields in the delivered raw record, so this adapter does not invent them. Record-kind codes remain available. Each value lands in the column of its kind (`value_i64`, `value_u64`, `value_f64`, `value_bool`, `value_text`, `value_bytes`), never narrowed; a value the database cannot hold (NaN where it has none, text with NUL in PostgreSQL) is written as no value and recorded as a loss, and stays exact in the evidence.

## When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The database user needs create-table, insert and select permissions in the reviewed database. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

## The plant model's tables

Set-up's "Plant model tables" adds, beside the rows, the plant model as its own tables (machines,
places and signals, with references between them and a current table per kind). A contract's
lines can rename those tables; the rows themselves are always the format's, so a line naming a
column the format does not write is not answered and adds no column.

## A site-owned database

When the site owns the database (a reviewed site layout with `existing = true`), Kyubi never
makes or changes a table there. The site makes the output's tables first: the evidence table
(named by the `table` setting) and each table of the format (`<table>_readings_v6`,
`<table>_context_sets_v6`, `<table>_gaps_v6`, `<table>_labels_v6` for `readable-row@6`). Open the output once before
they are there: it does not open, and its message names every missing table, then
`Make them with:` and the statements that make them, exactly the ones Kyubi runs on a database it
owns. A database administrator runs those statements as they are (for example with `psql -c`),
grants the output's account INSERT and SELECT on them, and opens the output again.

The real-server walk proves both halves (it needs a PostgreSQL bin folder in
`KYUBI_TEST_POSTGRES_BIN`, else an installed major under `/usr/lib/postgresql`):

```sh
cargo test -p native-postgres --test contract_walk -- --ignored --nocapture
```

Expect `a site-owned database named [...] missing; its set-up made them and 3 records arrived`.
