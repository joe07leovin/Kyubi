# ADR 0010: Parquet export

> **Current reading (2026-11-08):** Single acknowledged sealed-segment CLI export implemented.
> Later column/mapping/partition/automation proposal is not the exact shipped schema. Export
> does not authorize WAL deletion or prove cloud sync.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Sealed-segment CLI export implemented. Mapping and automatic export remain proposed.
- **Date:** 2026-10-30
- **Milestone:** M6b (after Kyubi Host, M6)

## Amendment (2026-12-01): the readable-row tables

`kyubi export-parquet` writes the rows of the CLR writer (hole 60), not the columns below: the
shipped `readable-row` format by default (`--format id@version` names another row format), one
Parquet file per profile table that has rows (`readings.parquet`, `gaps.parquet`,
`context_sets.parquet`), each with the audit columns (`kyubi_log`, `kyubi_log_genesis`,
`kyubi_position`, `kyubi_hash`, `kyubi_format`, `kyubi_contract`) before the profile's cells, typed
by its `[native.parquet]`. The destination is a new directory: claimed first (an existing one is
refused), each file staged beside it and moved in when the whole range is written; a record the
format refuses fails the export, records it declares not sent are skipped, and a value it writes as
no value (text holding NUL) is reported as a loss. The range's readings resolve their context
against the context set in force where the range starts (the newest one sealed before it, read as
if the log had been read from its start), never an empty one. An encrypted site seals each file. The site's
`parquet-columns.toml` and `quality-words.toml` no longer shape the export. The columns, file
layout and CLI slice below are the earlier reading.

## First CLI slice

`kyubi export-parquet --log <wal-dir> --from <segment-first-record>
--batch-rows <row-limit> <destination.parquet>` exports a single acknowledged
sealed segment. Find its first record in the segment filename. The destination
directory must support hard links for atomic publication without overwrite.
Choose the row limit for the collector's memory budget.

The current schema preserves the log, sequence, binary envelope hash and record
kind for every record. Readings include source address, channel ID, timestamps,
quality, and typed scalar values. Gaps include channel ID, cause code and span.
Other record kinds retain their evidence references. Opaque OPC UA payloads
retain their references and leave value columns empty. Applied mapping names,
units, batch context, and automatic partitioning remain follow-up work.

## Context

The live outputs serve the present: the API returns rows since a bookmark
(M3), Kyubi Host keeps the current value of each signal (M6). Both
read the log directly, and that stays so.

History is a different job. Data scientists train models on months of
readings, analysts query them, a historian is backfilled after an outage,
and the cloud keeps years of data. These tools read columnar files, and
Parquet is the common format: pandas, Polars, Spark, DuckDB, Databricks and
the cloud warehouses read it directly. Reading years of history through a
paged JSON API is slow and loads the edge; the WAL's own segment format
(ADR 0003) is built for durability and replay, not for queries.

The log is the record. Anything derived from it must say which sealed
record each value came from, and must be rebuildable from the log, so that
it can be checked and never becomes a second truth.

## Decision

### A side output from sealed segments

- The exporter reads **sealed segments only** (ADR 0003): a segment is
  sealed when the writer rolls over, so its content never changes. The
  open segment is never exported; the live outputs cover it.
- It is a **side output**: it reads the log through the `LogReplay` port,
  never writes to it, and nothing else waits for it. If it falls behind or
  fails, readings are still stored and served; it catches up from the
  oldest sealed segment without a file.
- **Files are derived and disposable.** Deleting them loses nothing; the
  exporter rebuilds them from the log. Given the same segment and the same
  mapping, it writes the same rows.

### One file per sealed segment, optionally regrouped by time

- By default, **one file per sealed segment**, named after the log and the
  segment's id range, for example
  `edge-salts/raw/00000000000000100001-00000000000000200000.parquet`. A file
  is written to a temporary name, synced, then renamed, so a reader never
  sees half a file.
- Optionally, files **per hour or per day** (by `t_wall`, UTC), for tools
  that partition by time: `.../date=2026-10-30/hour=14/part-<first id>.parquet`.
  A period's file is written once its period has ended and every segment
  that overlaps it is sealed.

### Columns

One row per record, in log order. Readings and gaps both appear: a gap is
a row with no value and its own cause and span, so silence stays explicit
in the history too.

| Column | Type | From |
|---|---|---|
| `time` | timestamp (ms, UTC) | the reading's `t_wall`; for a gap, its `last_seen` |
| `time_origin` | timestamp (ms, UTC), nullable | the source's timestamp, advisory (README §4) |
| `name` | string | the ISA-95 path from the mapping (ADR 0009), e.g. `gis/pbg/salts/u200/tk-201/level`; the channel's address when unmapped |
| `value_f64` | double, nullable | a floating-point reading (see value columns below) |
| `value_i64` | int64, nullable | an integer reading |
| `value_bool` | boolean, nullable | a boolean reading |
| `value_text` | string, nullable | a text or JSON reading |
| `unit` | string, nullable | the mapping's unit of measure |
| `quality` | string | the source's quality class (`good`, `uncertain`, `bad`), or `gap` for a gap |
| `gap_cause` | string, nullable | for a gap only: `disconnected`, `silence`, `overflow`, `downtime` or `encode_failure` (`GapCause`, ADR 0002 amendment 3) |
| `gap_start` | timestamp (ms, UTC), nullable | for a gap only: its `last_seen`, the channel's last reading before the gap |
| `gap_end` | timestamp (ms, UTC), nullable | for a gap only: its `detected_at`; with `gap_heartbeat_s`, each repeated gap row extends the span (ADR 0008) |
| `gap_lost` | uint64, nullable | for a gap that counted its loss (`diskLow`, or an `overflow` that counted what it dropped): how many values were lost (ADR 0002 amendment 16) |
| `batch` | string, nullable | the unit's batch id at that record (ADR 0009, batch context) |
| `phase` | string, nullable | the unit's phase at that record |
| `log` | string | the record's log, e.g. `edge-salts/raw` |
| `record` | uint64 | the record's id in that log (its record number) |
| `hash` | fixed binary (32) | the envelope's hash |

#### Value columns

A reading fills **at most one** value column, chosen by its payload
encoding (ADR 0002), and the value is **exact**: nothing is rounded,
scaled or converted between kinds. A reading's other value columns are
null; a gap's four are all null.

| Encoding | Column |
|---|---|
| `F64Be` | `value_f64`, as stored |
| `F32Be` | `value_f64`, widened (every `f32` is exactly a `f64`) |
| `I8`, `I16Be`, `I32Be`, `I64Be`, `U8`, `U16Be`, `U32Be` | `value_i64` |
| `U64Be` | `value_i64` when it is at most `i64::MAX`; otherwise `value_text` in decimal, so it is never wrapped |
| `Bool` | `value_bool` |
| `Utf8`, `Json` | `value_text` |
| `Bytes` | none; `record` points to the payload |

A NaN's payload bits are kept in the log, not in the file: a file holds a
NaN, and `record` leads to its exact bits.

- **Every row is traceable to its sealed record:** `log` and `record` are
  the `RecordRef`, and `hash` lets anyone check the row against the log
  without trusting the file.
- **The mapping names the rows, it is not sealed** (ADR 0009). Each file
  records, in its key-value metadata, the mapping's version (a hash of the
  mapping file) it was written with, and the log's head hash at that
  segment's end. After a mapping change, files can be rewritten from the
  log with the new names; the records do not change.
- The raw payload and its encoding are not copied: `record` points to
  them.

### Retention and the cloud

- An edge deletes segments only after the cloud has acknowledged them (ADR
  0004). Files for deleted segments can then be rebuilt from the cloud's
  import log, which holds the same records with the same hashes.
- The edge may keep only recent files, or none. The cloud is where long
  history is exported and kept.

### Architecture

- A new adapter crate, **`kyubi-parquet`**, built with the **`arrow`
  and `parquet` crates** (Apache Arrow's Rust implementation). It depends
  on core only: it reads records through `LogReplay`, names them through
  `MappingReader` (ADR 0009), and computes batch context with core's pure
  fold. It never depends on `kyubi-wal`.
- **Core** gains no I/O: the row building (record + mapping + batch
  context → row values) is a pure function in core, tested without
  Parquet, so other outputs can use the same rows.
- **`kyubi-bin`** wires it in: `export.parquet = { dir, group_by =
  "segment" | "hour" | "day", keep_days }` in `channels.toml`, and a
  command, `kyubi-bin export parquet --from <id> --to <id>`, to rebuild
  files on demand.
- It must learn when a segment is sealed. The WAL publishes its sealed
  segments already (`Published::segments`); the port for it is decided when
  M6b is planned.

### Tests

- Rows from a known log match a hand-written expectation, gaps included
  (cause, start and end).
- Each encoding lands in its value column with its exact value: extremes
  of every integer width, `u64` above `i64::MAX`, `f32` and `f64` edge
  values, NaN, infinities and `-0.0`.
- Every row's `log`, `record` and `hash` match the envelope in the log.
- Deleting the files and rebuilding them gives byte-identical rows (given
  the same mapping).
- Files are read back with an independent reader (DuckDB or pyarrow in CI)
  to show the format is standard.
- A crash during a write leaves no file under its final name.

## Consequences

- History reaches ML, analytics and historians in a standard format,
  without loading the live API.
- `arrow` and `parquet` are large dependencies (with their own compression
  codecs); they are confined to one adapter crate and covered by the M4b
  audit gate.
- Disk use grows on the edge unless retention is set; Parquet compresses
  well, typically to a fraction of the WAL's size.
- Files can show names that differ from earlier exports after a mapping
  change. The metadata says which mapping a file used; the record number
  stays the link.

## Alternatives considered

- **Query the API for history.** Paged JSON is slow for months of data and
  loads the edge.
- **Export from the open segment, live.** Rows would change while files
  are read, and the files could no longer be rebuilt identically. Live data
  is the API's and Kyubi Host's job.
- **CSV.** No types, larger, slower to read; Parquet is what the target
  tools read best.
- **A time-series database on the edge** (InfluxDB, TimescaleDB). A second
  store to run and secure, and a second truth; Parquet files stay derived
  from the log.
- **Arrow IPC / Feather.** Fast, but less widely supported by warehouses
  and historians than Parquet.

## Open questions

1. Values of channels that are not numbers, text or booleans (for example
   arrays or structures from OPC UA): one `value_text` as JSON, or left
   out with only the record number.
2. Whether the cloud's export runs per edge log or merges edges into one
   dataset partitioned by edge.
3. The port that tells the exporter a segment was sealed (above).
4. Default retention on the edge.
