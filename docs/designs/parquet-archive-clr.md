# Parquet archive on the CLR writer (hole 60, Parquet piece)

Status: design, revised after critique (2026-11-30), for a second critique before build.
Language: Rust (no web work). Read with `runtime-architecture.md`, `output-tables.md`,
`context/formats/README.md` and `telemetry.md` (hole 80, retention).

## What

The files and object storage output (native-parquet) writes only the CLR writer's `TypedRow`s
(`kyubi_clr::writer::Writer::rows`), one Parquet file series per table the profile names. Beside
them it keeps two tables of its own:

- **`_ledger`**: one row per log position saying what became of it. The ledger, not the data
  files, proves completeness, checks a replay and gives exactly-once.
- **`_raw`**: the sealed envelope of every position, bytes as sealed, whatever the profile did
  with it. This makes the archive a full copy of the raw log (see Retention below).

Every log position in the archive's range has one ledger row, one `_raw` entry, and one of:

| Disposition | Where the typed row lands | Ledger row carries |
|---|---|---|
| `written` | one row in its table's file (`readings`, `context_sets`, `gaps`) | position, hash, kind, table, losses |
| `not_sent` | nowhere (profile's `[not_sent]`) | position, hash, kind, the profile's why |
| `refused` | nowhere; the host sets it aside (a recorded loss) | position, hash, kind, why |

A position with no ledger row inside `[start, frontier)` is impossible by construction: a
commit is refused unless its ledger rows are contiguous from the frontier.

### Where the archive starts

`start.position` is the log's first position (`SeqId::FIRST`) unless the manifest names why not:
- `predecessor`: a v1 archive this one continues (its next position), or
- `evidence`: a cited record in the evidence log (a `SegmentRetired` id and hash, or another
  evidence record) that says the earlier positions are gone or archived elsewhere.

An empty archive whose first batch starts anywhere else, with neither, is refused with the
reason in words. It never quietly begins mid-log.

### Files

```
<dest>/<sha256(log)>/manifest.json                 v1, frozen (existing archives)
<dest>/<sha256(log)>/<sha>.parquet                 v1 parts, untouched
<dest>/<sha256(log)>/v2/manifest.json              the one commit point
<dest>/<sha256(log)>/v2/index/<sha>.json           closed chapters (immutable)
<dest>/<sha256(log)>/v2/t=<t>/w=<start_ms>/<sha>.parquet
<dest>/<sha256(log)>/v2/t=_ledger/p=<first>/<sha>.parquet
<dest>/<sha256(log)>/v2/t=_raw/p=<first>/<sha>.parquet
```

- `<t>` comes only from the profile's `[tables]`, validated as a plain name of at most 48 bytes;
  `_ledger` and `_raw` are the archive's own and no profile may name them.
- Data tables are split by receipt time (`w=`, as today `archive.rs:96`; a kind without a time
  takes the window of the position before it). `_ledger` and `_raw` are split by position range
  (`p=` first position), so they never depend on clocks.
- Data columns: the row's cells in profile order with types from `[native.parquet]`, plus the
  audit set (`kyubi_log`, `kyubi_log_genesis`, `kyubi_position`, `kyubi_hash`, `kyubi_format`,
  `kyubi_contract`), as InfluxDB carries it on every line.
- Ledger columns: `position` (u64), `hash` (32 bytes), `prev_hash`, `kind` (code),
  `disposition` (u8), `table` (null unless written), `why` (null when written), `format`
  (id@version), `losses` (list of {field, why} from `TypedRow::losses()`, empty when none).
- `_raw` columns: `position`, `hash`, `chunk` (u16), `bytes` (binary). An envelope larger than
  one chunk is split over rows; nothing is ever too large for `_raw`.
- A part never mixes formats or tables. A `format` change starts new parts.

**Windows paths.** With a long `<dest>` the path can pass 260 characters (64-hex log folder +
64-hex file name alone are 130). Folder writes go through `kyubi_fs` with the extended-length
form (`\\?\`) on Windows; the output's open check builds the longest possible path for its
settings and refuses to open, in words, if the filesystem cannot take it.

### Manifest v2

`{ version: 2, log, genesis, start: {position, predecessor | evidence | null},
frontier: {next, last_hash}, open: {per table: active part}, chapters: {count, head sha},
counts: {written, not_sent, refused}, retired: [names], orphans: [{name, last_modified}] }`

- A chapter closes every `chapter_positions` ledger rows (policy), by position, never by receipt
  time. The chapter file (`index/<sha>.json`) holds its first and last position, the parts per
  table with sha, rows and position range, and the previous chapter's sha. The manifest keeps
  only the open chapter and the head of the chain, so its size does not grow with age (today
  `files` grows until `max_manifest_bytes` stops the output).
- The pending intent that embeds the whole part as base64 in the manifest (`archive.rs:252`) is
  dropped: data files are written first under content names, then the manifest is swapped.

### Commit (one delivered batch)

1. Read the manifest (bounded). Folder: take the lease (`storage.rs:232`). Bucket: no lease
   exists (`lock()` is `None`), so the conditional swap in step 7 is the only guard.
2. Positions below `frontier.next`: the replay check (below); not written again.
3. Positions from `frontier.next`: must start exactly there with `prev_hash == last_hash`, else
   refused ("Archive frontier differs from sealed batch", as today).
4. `Writer::rows` over the whole batch, replayed positions included, so the context reader
   advances exactly as in one pass; only positions at or after the frontier are kept.
5. Per touched table and window, and for `_ledger` and `_raw`: append to the active part (read,
   digest-checked, rewritten, bounded by `file_bytes`) or start a new one.
6. Write each new file (folder: `kyubi_fs::save`; bucket: plain PUT). Names are the sha of the
   bytes, so writing the same batch twice writes the same names; the encoder is pinned
   deterministic (fixed writer properties and `created_by`, no wall clock in the file).
7. Swap the manifest: bucket `If-Match` the read ETag, or `If-None-Match: *` for the first;
   folder: save under the lease. Read back and compare, as today. The condition is chosen by a
   "commit point" flag the caller passes to `publish`, not by the name: today it is
   `name == "manifest.json"` (`storage.rs:76`), which `v2/manifest.json` would not match, so
   the v2 swap would go out unconditional.
   After a successful swap, the writer `HEAD`s every part the new manifest and its open chapter
   name (folder: stat). Any that is missing (deleted by another writer's sweep between this
   writer's upload and its swap) is uploaded again from the bytes still in hand; sha names make
   this idempotent. Only then does the commit go on to confirm. A part that cannot be restored
   is an error and the batch is not confirmed.
8. Remove parts listed in `retired`, then clear them in the next manifest. A remove that fails
   because a reader holds the file open (Windows sharing error at `storage.rs:270`) is
   reported, stays in `retired` and is tried again on a later commit. It never stops the output.
9. Orphans (below).
10. `Writer::commit(&batch)`; confirm through the last position, or return
    `Error::Refused { at }` with the refused row already in the ledger, so the host's next batch
    starts at `at + 1 == frontier.next`.

A row over `file_bytes` in its typed table is `refused` with why, never a stalled output (today
it errors at `archive.rs:231` and the output stops). Its `_raw` copy is still written, in chunks.

### Orphans (files no manifest or chapter names)

On a bucket another writer may be mid-commit, and its uploaded parts look exactly like
orphans. So:
- Each commit lists `v2/` through a new bounded `Destination::list(prefix)` (folder: read the
  directory; bucket: `ListObjectsV2`, paged, page count bounded by policy). Each entry carries
  its last-modified time (bucket: `LastModified`; folder: file mtime). New unnamed files are
  added to `orphans` and reported.
- The grace counts from the object's last-modified time, never from when this writer first saw
  it. Parts are sha-named, so a writer that lost a swap (`412`), restarted and re-uploads the
  same part writes the same name; that re-upload refreshes last-modified and so restarts the
  grace. A `first_seen` clock would not reset and could let another writer delete the part
  between that re-upload and its `If-Match` swap.
- An orphan is deleted only when all hold: its last-modified time is older than
  `orphan_grace_s` (policy, far longer than any commit), this writer has made a successful
  manifest swap after that last-modified time, and, checked immediately before the delete
  (`HEAD` on the manifest; folder: read its version), the manifest ETag is still the one this
  writer's own swap produced. If the ETag moved, another writer has committed since; the delete
  is skipped this round and the orphan is re-checked after this writer's next swap. A writer
  that uploaded the orphan before this writer's swap can no longer commit it: its `If-Match`
  fails, and any retry re-uploads the part first, restarting the grace.
- The listing can be stale by the time of the delete: another writer may re-upload the same
  sha-named part after the list (fresh last-modified) without having swapped yet, so the
  manifest ETag still matches. So immediately before each delete the sweeper `HEAD`s the part
  (folder: stat) and re-checks its last-modified against the grace; a part now inside the grace
  is skipped. The delete itself is conditional on the `HEAD`'s ETag where the store supports it:
  - local folder: no conditional delete, and none needed: the lease (step 1) admits one writer,
    so no re-upload can land between the stat and the delete.
  - AWS S3: `DeleteObject` with `If-Match: <etag>` (conditional deletes on general purpose
    buckets). Assumed until the bucket test runs.
  - MinIO: conditional `DeleteObject` support not confirmed. Assumed absent: plain delete after
    the `HEAD`, until the bucket test shows otherwise.
  Where the delete is unconditional, a re-upload can still fall between `HEAD` and delete; the
  writer's post-swap check (step 7) closes that: the swapping writer re-uploads any part its
  manifest names that is missing before it confirms.
- Only names that are a valid sha file under a valid table folder are ever deleted. Anything
  else is reported and left.

### Replay and rebuild check

- Replay (host resends positions below the frontier after a restart): each resent position's
  hash is compared with its ledger row, found in the open chapter or by walking the chapter
  chain back from the head, at most `max_replay_chapters` (policy). A mismatch or a missing
  chapter refuses delivery ("Replay evidence differs").
- **A replayed position whose ledger row is `refused` returns `Error::Refused { at }` again,
  never a confirm.** For a batch that covers one, the check stops at the first refused position
  `at`: positions before it are confirmed through `at - 1` and `Refused { at }` is returned with
  the ledger's why. The host then takes its normal set-aside path
  (`kyubi-sink-process/src/lib.rs:1655`, `refused` at 1910), exactly as the first time. This
  covers a kill after the ledger commit but before the host saved its bookmark. The set-aside of
  the same position twice must land as one entry; a test proves it (Failure below).
- Rebuild check (offline; `tests/readback.py` grown into a tool kept beside the package),
  anchored to retention: it reads `SegmentRetired` records from the evidence log and, for each,
  checks the receipt (range, chapter head sha, counts) against the archive. Then it walks
  chapters from the head and checks: the chapter sha chain; every file's sha; ledger positions
  contiguous from `start` to `frontier`; for every position, the sha over its `_raw` bytes
  equals the ledger hash and `prev_hash` equals the hash of the one before; every `written`
  ledger row has exactly one table row with the same position and hash; no table row lacks a
  ledger row; counts per disposition equal the manifest's.
- The check never rebuilds hashes from typed table cells. A `written` row with losses (for
  example text with NUL written as no value, listed in `losses`) is matched by position and
  hash only; the hash is rebuilt from `_raw`, which keeps the bytes as sealed.

### Retention (hole 80): why `_raw` is in this piece

`telemetry.md:459-461` says tier 2's "confirmation is a delivered position, so nothing retires
before it is archived". That only holds if delivered means a full copy. Without `_raw` it does
not: `not_sent` and `refused` positions are delivered (the host saves past them) but not stored.

Chosen: **the `_raw` table, here**, not an edit to telemetry.md. Why:
- The other fix (retire only ranges with zero `not_sent` and `refused`) would block retention
  forever for any profile that leaves a kind out, which most do, and for any single refusal.
- `_raw` makes telemetry's sentence true as written, so retention needs no new rule and the
  archive is tier 2 for any profile.
- One code path, no setting: there is no "raw on/off" switch. Cost is one compressed copy of
  each envelope; the load test reports it.

The archive's receipt for `SegmentRetired` is: the range, the chapter head sha after the last
position of the range, and the ledger counts over it. telemetry.md is unchanged.

### Existing archives (v1)

No rewrite: v1 parts stay where they are, byte for byte. The first v2 commit reads the v1
manifest and sets `start.predecessor` to its sha, next position and last hash; v2's `start` is
that next position, so the chain runs across both. A replay below the v1 frontier is checked
against v1 parts with today's code, moved to a read-only `v1.rs`. v1 has no `_raw`, so a v1
range is not a full copy: v1's own retention rule (none today) stays.

`v1.rs` is removed when no v1 archive is left to upgrade, not on a date: the installer's upgrade
step reports any archive still without a v2 manifest; when the sites we ship to report none, the
next release drops `v1.rs` and a replay below a v2 `start` with a predecessor is refused in words.
v1 files stay plain Parquet that any reader opens; the offline check keeps reading them.

## Where (checked in code on origin/main and main-work/hole-60-rest)

- `crates/native-parquet/src/archive.rs`: `Manifest`, `Part`, `Pending` (10-34), `finish_pending`
  (71), `window` (96), `deliver` (105), replay check (136-164), empty-archive rule (181), oversize
  error (231). Rewritten around the ledger; v1 reading moves to a new `v1.rs`.
- `crates/native-parquet/src/part.rs`: `encode` and `verifies` on `kyubi_presentation::arrow`'s
  `numeric_batch`. Replaced by an encoder from `TypedRow` cells to Arrow by `[native.parquet]`,
  plus the ledger and `_raw` encoders.
- `crates/native-parquet/src/lib.rs`: `mapped_layout`, the `mapping_lines` setting, `Native`
  backend. Takes a `Writer` under one `format` setting, as native-influxdb does on hole-60-rest
  (`deliver` at its lib.rs:301). **Implements `resume()`**: the `Destination` default is a no-op
  (`kyubi-sink-process/src/lib.rs:226`); native-influxdb implements it on hole-60-rest. It hands
  the record in force to the writer before the next batch, so the context reader starts where an
  uninterrupted run would. The byte-identical kill test depends on it.
- `crates/native-parquet/src/storage.rs`: `publish` (74; condition by name at 76 becomes a
  commit-point flag), `reachable` (gains a conditional-write probe), `lock` (232-242, `None` for
  buckets), `remove` (270, sharing errors become a reported retry), new `list(prefix)` bounded.
- `crates/native-parquet/tests/{conformance.rs, readback.py, bucket.py}`.
- `connectors/native-parquet/`: `setup.toml` (`mapping_lines` gives way to `format`),
  `policy.toml` (`max_replay_chapters`, `chapter_positions`, `orphan_grace_s`, `max_list_pages`,
  `max_ledger_rows`), `versions.toml` (a `carries` entry), new `formats.toml` (`family = "row"`).
- `context/formats/readable-row.toml` (v3, shared with PostgreSQL): no `[[gap_field]]`, no
  `gaps` table, no `[not_sent]`. Becomes `readable-row@4`; v3 is no longer shipped.
- `crates/kyubi-clr/tests/writer.rs:36-37` (`readable-row@3` as the row-profile example) moves
  to `readable-row@4`.
- `context/edge/parquet-readings.toml` → `parquet-tables@2` naming each table's fields from the
  profile (as `influx-series@2` does).
- `crates/kyubi-bin/tests/output_agrees.rs:688` (`native_parquet::file`), and the output guard in
  `crates/kyubi-connectors/tests/architecture.rs` (hole-60-rest, around 1613) which Parquet joins.

## Why

- With kinds declared not sent and rows split by table, position ≠ row index in any one file.
  Today's frontier (`first + rows`), replay offset and "empty archive must start at the first
  record" all depend on that, so they break the moment Parquet moves to the CLR writer.
- A ledger row per position keeps "no silent holes" provable; `_raw` makes the archive a real
  copy of the log, which is what retention needs.
- The manifest stops growing forever and stops carrying whole files inside itself.

## Blast radius

- native-parquet for code, plus one `Destination` method (`list`) and one `publish` flag in its
  own storage.rs. Setting `mapping_lines` → `format` (a recorded upgrade through `versions.toml`
  `carries`; contracts signed on `parquet-readings@1` are refused and signed again).
- `readable-row@4` replaces v3. One shipped version per format id: `Writer::selected` refuses any
  other version ("is not here"), so PostgreSQL cannot stay on v3. The PostgreSQL SQL move (the
  next hole 60 piece) targets `readable-row@4`. Until it lands, native-postgres does not read the
  profile (no crate outside kyubi-clr names `readable-row`), so it is unaffected. The only
  version-named uses are `kyubi-clr/tests/writer.rs:36-37`; the unversioned profile tests in
  `kyubi-clr/tests/output.rs` read v4 and grow cases for its gaps table and `[not_sent]`.
- Readers of the archive: anyone globbing `*.parquet` under the log folder now also sees
  `v2/t=...` folders, including `_ledger` and `_raw`; v1 queries keep working on v1 files.

## Downstream

- **Retention (hole 80)**: gets its receipt and a full copy; telemetry.md needs no change.
- Telemetry's `DataGap` lost-value columns land in the `gaps` table through `readable-row@4`'s
  `gap_lost` field; its planned edit to `readback.py` goes to the v2 check.
- `kyubi-parquet` and `kyubi-role-exports/src/parquet_export.rs` (offline export) stay on
  `kyubi_presentation::arrow`; moving export to the same encoder is a follow-up, so "one
  encoder" is not claimed early.
- Hole 62 (Parquet catalog schema in describe): describe answers per table from `parquet-tables@2`.

## Tests (rules 14)

Load
- 1,000,000 positions, mixed kinds (readings, context sets, gaps, two not-sent kinds), 50+
  windows: bytes read and written per batch, counted through the storage seam, stay within a
  fixed bound as the archive grows (work ∝ batch + active parts, never ∝ archive); manifest size
  flat after the first chapters; ledger and `_raw` counts equal positions.
- **One-record batches** with 16 MiB parts: each batch rewrites the active parts, so the test
  reports bytes written per record. The bound it asserts is `file_bytes` per batch; the shipped
  `file_bytes` default is set from what this test shows keeps up with the package's rate
  (measured, not assumed).
- The package's max batch with `file_bytes` small enough to force part rolls every batch.

Failure (fault-injecting `Destination` seam, folder and bucket)
- Kill after each step of the commit (each file write, manifest swap, removal), with `resume()`
  in use: on restart the host replays from its checkpoint and the archive ends byte-identical
  to an uninterrupted run; no position twice, none missing.
- Kill after a ledger commit with a `refused` row, before the host saved: the replay returns
  `Refused { at }` again, the host sets aside once (one entry), the next batch starts at `at + 1`.
- Manifest swap refused (`412`) by a second writer: no confirm; the loser stops with
  "Concurrent archive writer". The v2 manifest PUT carries `If-Match` (asserted on the wire).
- Two writers on one bucket, one paused between its part uploads and its swap: the other never
  deletes those parts before the grace period and its own swap; after both, the paused one's
  swap fails and nothing it named is missing. Then the re-upload case: the paused one restarts
  after its `412` with its parts already past the grace, re-uploads the same sha-named parts and
  pauses again before its swap while the other commits and sweeps; the re-uploaded parts are not
  deleted (fresh last-modified), its retried swap succeeds and every part it names is present.
  Also: a manifest swap by a third writer between the sweeper's own swap and its delete makes
  the sweeper skip the delete (ETag no longer its own).
  Then the stale-listing case, in this exact order: the sweeper lists (the paused writer's parts
  past the grace); the paused writer re-uploads the same sha-named parts; the sweeper deletes
  using its stale listing while the manifest ETag is still its own. Asserted: the sweeper's
  pre-delete `HEAD` sees the fresh last-modified and skips (folder and every store); with the
  `HEAD` forced to race the re-upload, the conditional delete fails on stores that support it,
  and on stores without it the paused writer's post-swap `HEAD` finds the part missing and
  re-uploads it before confirming. In every variant the paused writer's swap succeeds, it
  confirms, and every part its manifest names is present.
- Lost answer to a manifest PUT that did succeed: the next attempt sees the frontier past the
  batch and confirms by replay check.
- A part held open by a reader during removal (Windows): reported, retried on a later commit,
  output keeps running.
- A refused record mid-batch: records before it written, it in the ledger as `refused` and in
  `_raw`, the host's next batch starts after it.
- A `format` change mid-log: new parts, ledger records both formats, rebuild check holds.
- v1 archive continues into v2: chain holds across; a replay into v1 range checked by `v1.rs`.
- An empty archive offered a first batch mid-log, with no predecessor or evidence: refused.

Hostile
- Manifest, chapter, ledger and listing read from a bucket others can write: oversize, unknown
  fields, bad sha names, `..` or `/` in a table name, a table the profile does not name, chapter
  chain loops, counts that do not add up, a part whose sha differs, a listing that never ends:
  each refused with its own words, nothing deleted.
- A tampered table row, ledger row or `_raw` row is found by the rebuild check.
- A bucket that ignores `If-None-Match`/`If-Match`: the probe in `reachable` finds it and the
  output refuses to open, said in words.
- Records: text with NUL (written with a loss, rebuild check still holds through `_raw`), values
  at every edge of `kyubi_clr::writer::matrix`, a context set larger than `file_bytes`, a flood
  of one not-sent kind: each lands as written, a recorded loss, or `refused`, never a stall.
- Windows: `<dest>` plus the longest table name past 260 characters: writes through the long
  form, or the output refuses to open in words.

Agreement: `output_agrees.rs` reads each table file back and compares it with
`parquet-tables@2`; the CLR output guard is red on a planted encoder in native-parquet.

## Not covered

- Glob readers (DuckDB, Athena) that ignore the manifest can see a superseded active part or an
  uncommitted file for a moment. Correct reading is through the manifest. Iceberg or Delta would
  close this; not chosen here.
- Encryption of the Parquet files (setup still requires `plaintext = approved`).
- Retention, deletion and `SegmentRetired` themselves (hole 80).
- Moving the offline export to the TypedRow encoder.
- Buckets without conditional writes or listing are refused, not supported.
- Proven vs assumed: everything here is design. Assumed until the bucket test runs against each
  pilot store (AWS, MinIO): `If-Match` on PUT is honoured, `If-Match` on
  `DeleteObject` is honoured on AWS and absent on MinIO, and `ListObjectsV2` shows a part soon
  enough after upload for the grace period to cover it.
