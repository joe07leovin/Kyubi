# Parquet archive on the CLR writer (hole 60, Parquet piece)

Status: design, for critique before build. Language: Rust (no web work). Read with
`runtime-architecture.md`, `output-tables.md`, `context/formats/README.md` and, for retention,
`telemetry.md` on main-work/telemetry-design (hole 80).

## What

The files and object storage output (native-parquet) writes only the CLR writer's `TypedRow`s
(`kyubi_clr::writer::Writer::rows`), one Parquet file series per table the profile names, and
keeps a **ledger**: one row per log position saying what became of it. The ledger, not the data
files, is what proves completeness, checks a replay and gives exactly-once.

Every log position in the archive's range is exactly one of:

| Disposition | Where it lands | Ledger row carries |
|---|---|---|
| `written` | one row in its table's file (`readings`, `context_sets`, `gaps`) | position, hash, kind, table |
| `not_sent` | nowhere but the ledger | position, hash, kind, the profile's why (`[not_sent]`) |
| `refused` | nowhere but the ledger; the host sets it aside (a recorded loss) | position, hash, kind, why |

A position with no ledger row inside `[start, frontier)` is impossible by construction: a
commit is refused unless its ledger rows are contiguous from the frontier. Positions before
`start` are a declared gap (the archive's first position and why, in the manifest).

### Files

```
<dest>/<sha256(log)>/manifest.json            v1, frozen (existing archives)
<dest>/<sha256(log)>/<sha>.parquet            v1 parts, untouched
<dest>/<sha256(log)>/v2/manifest.json         the one commit point
<dest>/<sha256(log)>/v2/index/<sha>.json      closed chapters (immutable)
<dest>/<sha256(log)>/v2/table=<t>/window=<start_ms>/<sha>.parquet
<dest>/<sha256(log)>/v2/table=_ledger/window=<start_ms>/<sha>.parquet
```

- `<t>` comes only from the profile's `[tables]` (validated as a plain name); `_ledger` is the
  archive's own and no profile may name it.
- Data columns: the row's cells in profile order with types from `[native.parquet]`, plus the
  audit set as columns (`kyubi_log`, `kyubi_log_genesis`, `kyubi_position`, `kyubi_hash`,
  `kyubi_format`, `kyubi_contract`), as InfluxDB carries it on every line.
- Ledger columns: `position` (u64), `hash` (32 bytes), `prev_hash` (first row of a part only is
  checked; all are stored), `kind` (code), `disposition` (u8), `table` (text, null unless
  written), `why` (text, null when written), `format` (id@version).
- A part never mixes formats or tables. A `format` change starts new parts; the ledger says
  which format each position was written under.
- Window = the record's receipt time, as today (`archive.rs:96`), extended to every kind that
  has one; a kind without a time takes the window of the position before it, so the ledger
  stays in position order across windows.

### Manifest v2

`{ version: 2, log, genesis, start: {position, why}, frontier: {next, last_hash},
predecessor: {v1 manifest sha, v1 next, v1 last_hash} | null, open: {per table: active part},
chapters: {count, head sha}, counts: {written, not_sent, refused}, retired: [names] }`

- Closing a window moves its parts into a chapter file (`index/<sha>.json`: first and last
  position, parts per table with sha, rows and position range, previous chapter's sha). The
  manifest keeps only the open window and the head of the chapter chain, so its size does not
  grow with the archive's age (today `files` grows until `max_manifest_bytes` stops the output).
- The pending intent that embeds the whole part as base64 in the manifest (`archive.rs:252`) is
  dropped: data files are written first under content names, then the manifest is swapped.

### Commit (one delivered batch)

1. Read the manifest (bounded); take the folder lease (`storage.rs:232`).
2. Positions below `frontier.next`: the replay check (below); not written again.
3. Positions from `frontier.next`: must start exactly there with `prev_hash == last_hash`, else
   refused ("Archive frontier differs from sealed batch", as today).
4. `Writer::rows` over the whole batch, replayed positions included, so the context reader
   advances exactly as in one pass; only positions at or after the frontier are kept.
5. Per touched table and window: append to the active part (read, digest-checked, rewritten,
   bounded by `file_bytes`) or start a new one; same for the ledger part.
6. Write each new file (folder: `kyubi_fs::save`; bucket: plain PUT). Names are the sha of the
   bytes, so writing the same batch twice writes the same names; the encoder is pinned
   deterministic (fixed writer properties and `created_by`, no wall clock in the file).
7. Swap the manifest: bucket `If-Match` the read ETag, or `If-None-Match: *` for the first
   (`storage.rs:74`); folder: save under the lease. Read back and compare, as today.
8. Remove superseded parts listed in `retired`, then clear them in the next manifest (restartable,
   as today). Files under `v2/` that no manifest or chapter names are swept only when their
   name is a valid sha file under a valid table; anything else is left and reported.
9. `Writer::commit(&batch)`; confirm through the last position, or return
   `Error::Refused { at }` with the refused row already committed in the ledger, so the host's
   next batch starts at `at + 1 == frontier.next`.

A row over `file_bytes` alone is `refused` with why, never a stalled output (today it errors at
`archive.rs:231` and the output stops).

### Replay and rebuild check

- Replay (host resends positions below the frontier after a restart): each resent position's
  hash is compared with its ledger row, found through the open window or by walking the chapter
  chain back from the head, at most `max_replay_chapters` (policy). A mismatch or a missing
  chapter refuses delivery ("Replay evidence differs"). This works for every disposition,
  unlike today's check, which reads the row at `position - part.first` in one file stream
  (`archive.rs:136-164`) and so assumes every position is a row.
- Rebuild check (offline, `tests/readback.py` grown into a tool kept beside the package):
  walk chapters from the head; check the chain of chapter shas, every file's sha, that ledger
  positions are contiguous from `start` to `frontier` with the hash chain holding
  (`prev_hash` of each = `hash` of the one before), that every `written` ledger row has exactly
  one row in its table with the same position and hash, and that no table row lacks a ledger
  row. Counts per disposition must equal the manifest's.

### Existing archives (v1)

No rewrite: v1 parts stay where they are, byte for byte (they are evidence, named by their sha).
The first v2 commit reads the v1 manifest and sets `predecessor` to its sha, next position and
last hash; v2's `start` is that next position, so the chain runs across both. A replay below
the v1 frontier is checked against v1 parts with today's code, moved to a read-only `v1.rs`.
**End date 2027-03-31**: after the first release past that date `v1.rs` is removed, and a replay
below the v2 start is refused with the reason in words. v1 files stay plain Parquet that any
reader opens; the offline check keeps reading them.

## Where (checked in code on origin/main 7980704 and origin/main-work/hole-60-rest cde8555)

- `crates/native-parquet/src/archive.rs`: `Manifest`, `Part`, `Pending` (10-34), `finish_pending`
  (71), `window` (96), `deliver` (105), replay check (136-164), empty-archive rule (181), oversize
  error (231). Rewritten around the ledger; v1 reading moves to a new `v1.rs`.
- `crates/native-parquet/src/part.rs`: `encode` and `verifies` on `kyubi_presentation::arrow`'s
  `numeric_batch`. Replaced by an encoder from `TypedRow` cells to Arrow by `[native.parquet]`,
  plus the ledger encoder.
- `crates/native-parquet/src/lib.rs`: `mapped_layout` from `context/edge/parquet-readings.toml`
  and `config/parquet-columns.toml`, the `mapping_lines` setting, `Native` backend (no `resume`
  or `contract` yet). Takes a `Writer` under one `format` setting, as native-influxdb does on
  hole-60-rest (`deliver` at its lib.rs:301).
- `crates/native-parquet/src/storage.rs`: `publish` with `if-match`/`if-none-match` (74),
  `reachable` (probe), `lock` (232), `remove` (270). Gains a conditional-write probe.
- `crates/native-parquet/tests/{conformance.rs, readback.py, bucket.py}`.
- `connectors/native-parquet/`: `setup.toml` (`mapping_lines` gives way to `format`),
  `policy.toml` (`max_replay_chapters`, `max_ledger_rows`), `versions.toml` (a `carries` entry),
  new `formats.toml` (`family = "row"`).
- `context/formats/readable-row.toml` (v3, shared with PostgreSQL): has no `[[gap_field]]`, no
  `gaps` table and no `[not_sent]`. Needs `readable-row@4`.
- `context/edge/parquet-readings.toml` → `parquet-tables@2` naming each table's fields from the
  profile (as `influx-series@2` does).
- `crates/kyubi-bin/tests/output_agrees.rs:688` (`native_parquet::file`), and the output guard in
  `crates/kyubi-connectors/tests/architecture.rs` (hole-60-rest, around 1613) which Parquet joins.

## Why

- With some kinds declared not sent and rows split by table, position ≠ row index in any one
  file. Today's frontier (`first + rows`), replay offset and "empty archive must start at the
  first record" all depend on that, so they break the moment Parquet moves to the CLR writer.
- A ledger row per position is the cheapest way to keep "no silent holes" provable: it is one
  small row per record, written in the same commit, and it is what retention (hole 80) needs as
  the archive's receipt.
- The manifest stops growing forever and stops carrying whole files inside itself.

## Blast radius

- native-parquet only for code; its setting `mapping_lines` → `format` (a recorded upgrade
  revision through `versions.toml` `carries`; contracts signed on `parquet-readings@1` are
  refused and signed again, as Kafka's v3 contracts were).
- `readable-row@4` changes the PostgreSQL output's profile too (gaps table and `[not_sent]`);
  its SQL move is the next hole 60 piece, so both land on v4 together or PostgreSQL stays pinned
  on v3 until it moves.
- Readers of the archive: anyone globbing `*.parquet` under the log folder now sees v1 parts and
  `v2/table=...` folders; v1 queries keep working on v1 files only.

## Downstream

- **Retention (telemetry.md, hole 80)**: it names native-parquet as tier 2 and wants an "archive
  receipt" in `SegmentRetired`. This design supplies it: the manifest's sha, the chapter head
  and the ledger counts over the retiring range. It does not decide retention. One gap it hands
  over: a range with `not_sent` or `refused` rows is not a full copy of the raw log, so hole 80
  must either retire only ranges whose receipt shows zero of both, or ship a profile that writes
  every kind (a sealed-envelope table). That choice is hole 80's, not this piece's.
- Telemetry's `DataGap` lost-value columns land in the `gaps` table through `readable-row@4`'s
  `gap_lost` field; its planned edit to `readback.py` goes to the v2 check, not the v1 rows.
- `kyubi-parquet` and `kyubi-role-exports/src/parquet_export.rs` (offline export) stay on
  `kyubi_presentation::arrow`; moving export to the same encoder is a follow-up, named here so
  "one encoder" is not claimed early.
- Hole 62 (Parquet catalog schema in describe): describe answers per table from `parquet-tables@2`.

## Tests (rules 14)

Load
- 1,000,000 positions, mixed kinds (readings, context sets, gaps, two not-sent kinds), across
  50+ windows: bytes read and written per batch, counted through the storage seam, stay within a
  fixed bound as the archive grows (work ∝ batch + active part, never ∝ archive); manifest size
  flat after the first chapters; ledger and table counts equal positions.
- Same at the package's max batch with `file_bytes` small enough to force part rolls every batch.

Failure (fault-injecting `Destination` seam, folder and bucket)
- Kill after each step of the commit (each file write, manifest swap, removal): on restart the
  host replays from its checkpoint and the archive ends byte-identical to an uninterrupted run;
  no position twice, none missing; orphans swept.
- Manifest swap refused (`412`) by a second writer: no confirm; the loser stops with
  "Concurrent archive writer".
- Lost answer to a manifest PUT that did succeed: next attempt sees the frontier past the batch
  and confirms by replay check.
- A refused record mid-batch: the records before it written, it in the ledger as `refused`, the
  host's next batch starts after it.
- A `format` change mid-log: new parts, ledger records both formats, rebuild check holds.
- v1 archive continues into v2: chain holds across; a replay into v1 range checked by `v1.rs`.

Hostile
- Manifest, chapter and ledger read from a bucket others can write: oversize, unknown fields,
  bad sha names, `..` or `/` in a table name, a table the profile does not name, chapter chain
  loops, counts that do not add up, a part whose sha differs: each refused with its own words,
  nothing deleted.
- A tampered table row or ledger row is found by the rebuild check (sha and hash chain).
- A bucket that ignores `If-None-Match`/`If-Match`: the probe in `reachable` finds it and the
  output refuses to open, said in words.
- Records: text with NUL, values at every edge of the value matrix
  (`kyubi_clr::writer::matrix`), a context set larger than `file_bytes`, a flood of one
  not-sent kind: each lands as written, a recorded loss, or `refused`, never a stall.

Agreement: `output_agrees.rs` reads each table file back and compares it with
`parquet-tables@2`; the CLR output guard is red on a planted encoder in native-parquet.

## Not covered

- Glob readers (DuckDB, Athena) that ignore the manifest can see a superseded active part or an
  uncommitted file for a moment. Correct reading is through the manifest. Iceberg or Delta table
  formats would close this; not chosen here.
- Encryption of the Parquet files (setup still requires `plaintext = approved`).
- Retention, deletion and `SegmentRetired` themselves (hole 80).
- Moving the offline export to the TypedRow encoder (named above).
- Buckets without conditional writes are refused, not supported.
- Proven vs assumed: everything here is design. That S3-compatible stores in the pilot (AWS,
  MinIO) honour `If-Match` on PUT is assumed until the bucket test runs against each.
