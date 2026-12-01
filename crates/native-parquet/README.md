# native-parquet

The Parquet archive output: every sealed record as the CLR writer's typed rows, a `_ledger` row
and the `_raw` bytes, in Parquet on a folder or an `s3://` bucket, with one manifest as the commit
point. The design is `docs/designs/parquet-archive-clr.md`; the package's data (policy, setup,
formats, versions) is `connectors/native-parquet/`.

## What it keeps and what it does not

- **Audit columns come from the CLR writer.** `kyubi_clr::output::Audit::columns()` gives every
  audit field as a typed column of each `TypedRow`; this package writes what it lists, typed by
  the format's `[native.parquet]`, and holds no list of them. The format must name a native type
  for each of `Audit::column_types()`.
- **A commit does not list the archive.** The scan for unused files runs every `orphan_scan_s`,
  `max_list_pages` pages and `max_walk_entries` directory entries a commit at most, from a cursor
  that keeps one open folder per level, so a page never reads a folder whole.
  A folder removes what it finds under its lease; a bucket only counts it. A scan that loses
  its place (a folder or a bucket that refuses its token, or a filter rebuilt after a merge)
  begins again and drops what it counted; a folder it cannot read is skipped and
  reported (`orphans.unreadable`), and a failed sweep is reported (`orphans.sweep_failed`),
  never a failed delivery.
- **Names of closed chapters' parts are a fixed-size filter** (`named_filter_bytes`), read
  `sweep_chapters` chapters a commit and again after a merge. Nothing is removed until it is whole;
  a mistake of the filter keeps a file, never removes a named one, and what it keeps beyond the
  names it was given is reported as a floor (`orphans.kept_unknown`).
- **A folder listing never follows a link or a junction** (each folder is opened through
  `kyubi_fs::PlainDir`, which refuses a link as it opens: only a symbolic link or a
  junction is skipped, a OneDrive or deduplicated folder is listed) and goes at most
  `max_walk_depth` below `v2`.
- **A held output is held on the host.** A removal hold, or a replay further back than
  `max_replay_chapters`, is answered as `Held` over the package protocol (`Outcome::Held`): the
  host shows the output held with the reason, counting no failure.

## Checks

    cargo test -p native-parquet
    cargo test -p kyubi-clr

The rebuild check (`tests/readback.py`) and the bucket simulator (`tests/bucket.py`) need the
Python named by `KYUBI_PARQUET_DUCKDB_PYTHON` (`tools/build-tools.toml`).
