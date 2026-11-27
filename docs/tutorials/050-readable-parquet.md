# Read a pressure history from Parquet files

A Parquet archive works like a folder of gauge readings with an index. For each log, `manifest.json` lists the current files and their SHA-256 digests. A file can contain readings, gaps and other sealed records. A disconnect has an empty measurement and its own evidence hash.

## Try the pump fixture

From the lane checkout, run the affected check on the Mac mini. Its Python environment needs the DuckDB module and `KYUBI_PARQUET_DUCKDB_PYTHON` set to that interpreter.

```powershell
powershell -ExecutionPolicy Bypass -File mini-check.ps1
```

Look for `duckdb_reads_sealed_rows_after_restart_and_overlapping_replay ... ok` in the test log. The fixture delivers a pressure reading, restarts the destination, then delivers the first reading again, a second reading, and a disconnect. DuckDB opens the two files in the manifest and checks these results.

| Record | Pressure | Quality | Native status | Gap cause |
|---|---:|---|---:|---:|
| 1 | 51 | good | 192 | |
| 2 | 52 | good | 192 | |
| 3 | | gap | | 1 |

## Connect an archive

In connection setup, choose **Parquet**. Enter an absolute folder or an `s3://bucket/prefix` destination. For a compatible bucket, set the region and service endpoint. Supply access and secret key references for the bucket. Set the file window in milliseconds and the maximum file size in bytes. The window uses the sealed receive time. Records without a receive time form separate files.

To name the numeric reading column as in the fixture, enter `[{"part":"value","field":"pressure","by":"operator"}]` under **Output columns**. Select **Allow readable Parquet**, review the destination, and sign setup. Anyone with read access to these files can read the measurements.

Use the files named in the log's manifest when querying the archive. If a file was replaced while opening a snapshot, refresh the manifest. With DuckDB's Python module installed, run this from the folder containing the manifest.

```python
import json
from pathlib import Path
import duckdb

parts = json.loads(Path("manifest.json").read_text())["files"]
paths = [part["file"] for part in parts]
print(duckdb.connect().execute(
    "SELECT record, pressure, quality, status, gap_cause "
    "FROM read_parquet(?) ORDER BY record", [paths]
).fetchall())
```

## If delivery stops

If one record exceeds the file size limit, increase the limit in signed setup and retry. If storage goes offline during publication, the bookmark stays at the last confirmed batch. On recovery the destination finishes the pending file and verifies replay against sealed hashes.

For an offline export from an encrypted site, the command prints that it wrote a Kyubi envelope. Use the same site configuration and state directory to open it with `kyubi keys open-file ENVELOPE NEW.parquet --purpose export`.
