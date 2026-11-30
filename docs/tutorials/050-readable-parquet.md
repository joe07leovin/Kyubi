# Read a pressure history from Parquet files

A Parquet archive works like a filing cabinet with a register at the front. Every record the
site sealed gets one line in the register (`_ledger`): written to a table, not sent by this
format (with why), or refused (with why). Behind it sit the tables the output's format names
(`readings`, `context_sets`, `gaps`), and a sealed copy of every record exactly as the site kept
it (`_raw`). The register, not the tables, proves nothing is missing.

## Try the pump fixture

From the lane checkout, run the affected check (`python tools/affected.py`). Its Python
environment needs the DuckDB module and `KYUBI_PARQUET_DUCKDB_PYTHON` set to that interpreter.
Look for `every_position_has_its_ledger_row_raw_copy_and_row_and_the_rebuild_check_holds ... ok`.
The fixture delivers 300 records of every kind (readings over many seconds, gaps, context sets
and check results this format does not send), restarts the output part way, then delivers an
overlap again. The offline check (`crates/native-parquet/tests/readback.py`) then rebuilds the
proof: every file's digest, the register's chain, each record's sealed bytes, and every written
row against its register line.

## Connect an archive

In connection setup, choose **Parquet**. Enter an absolute folder or an `s3://bucket/prefix`
destination. For a bucket, set the region and service endpoint and supply the access and secret
key references. The output checks a bucket honours conditional writes before it writes; one that
does not is refused, in words. Choose the format (`readable-row@4`), the file window (receipt
time) and the largest file size. Select **Allow readable Parquet**, review and sign.

The files land under `<destination>/<log folder>/v2/`:

```
manifest.json                       the one commit point
index/<first>-<link>.json           closed chapters (every 1024 records)
t=readings/w=<start ms>/<sha>.parquet
t=_ledger/p=<first>/<sha>.parquet
t=_raw/p=<first>/<sha>.parquet
```

Read through the manifest and its chapters: a reader that globs `*.parquet` may for a moment
see a file a commit has not named yet. With DuckDB's Python module installed, from the log
folder:

```python
import json
from pathlib import Path
import duckdb

m = json.loads(Path("v2/manifest.json").read_text())
parts = list(m["open"]["parts"])
head = m["chapters"].get("head")
while head:
    c = json.loads(Path(f"v2/index/{head['first']}-{head['link']}.json").read_text())
    parts += c["parts"]
    head = c.get("previous")
paths = [f"v2/t={p['table']}/{p['key']}/{p['sha']}.parquet" for p in parts if p["table"] == "readings"]
print(duckdb.connect().execute(
    "SELECT kyubi_position, point, value_i64, value_f64, quality "
    "FROM read_parquet(?) ORDER BY kyubi_position", [paths]
).fetchall())
```

To check an archive yourself: `python crates/native-parquet/tests/readback.py <log folder>`.
It prints the counts per disposition, or what differs, in words.

## If a record is refused

A record whose row alone is larger than the file size is refused, with why, and set aside by the
host; its sealed copy is still in `_raw` and its register line says why. Raise the file size in
signed setup if such records are expected. A restart that resends it is refused again from the
register, never written twice.

## Unused files on a bucket

Nothing on a bucket is ever deleted automatically. A writer that lost a race leaves its uploaded
files unnamed; the output counts them (count, size, oldest) every hour and keeps the count in
the manifest's `orphans`. (Showing it on the output's screen and as telemetry gauges is not
wired yet.)
Removing them is a signed operation by a key named in **Who may remove unused files**: it pauses
every writer to this archive (the screen says who started it), deletes only files nothing names,
can merge small files, then resumes. A pause whose signature does not verify keeps writing
paused and says so; files are never lost to it. The removal is built and tested in the package;
the screen's Remove action that starts it is not wired yet.

## Archives written before this version

An older archive (`manifest.json` beside its files, no `v2/` folder) is left byte for byte as it
is. The first delivery after the upgrade starts `v2/` at the record after the old archive's last
and names the old manifest as its predecessor, so the chain runs across both.
