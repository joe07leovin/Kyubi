"""Independently compare manifest entries and DuckDB rows to the original seals."""
import hashlib
import json
from pathlib import Path
import sys

import duckdb

directory, first, reading_hash, next_hash, gap_hash, cause, lost = sys.argv[1:]
directory = Path(directory)
first = int(first)
parts = json.loads((directory / "manifest.json").read_text())["files"]
assert len(parts) == 2
paths = [directory / part["file"] for part in parts]
assert set(paths) == set(directory.glob("*.parquet"))
for path, part in zip(paths, parts):
    data = path.read_bytes()
    assert data[:4] == data[-4:] == b"PAR1"
    assert hashlib.sha256(data).hexdigest() == part["sha256"]

rows = duckdb.connect().execute(
    "SELECT record, lower(hex(hash)), pressure, quality, status, gap_cause, gap_lost "
    "FROM read_parquet(?) ORDER BY record",
    [[str(path) for path in paths]],
).fetchall()
expected = [
    (first, reading_hash, 51.0, "good", 192, None, None),
    (first + 1, next_hash, 52.0, "good", 192, None, None),
    (first + 2, gap_hash, None, "gap", None, int(cause), int(lost)),
]
assert rows == expected, (rows, expected)
print(rows)
