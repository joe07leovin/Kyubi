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
<dest>/<sha256(log)>/v2/index/<first>.json         closed chapters (rewritten only under hold)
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
  `kyubi_contract`), as InfluxDB carries it on every line. The audit set is the CLR writer's, not
  this package's: `kyubi_clr::output::Audit::columns()` gives each field as a typed column (name,
  `ColumnType`, `Cell`) through every `TypedRow`, in the order of the message headers; the
  package writes whatever it lists, typed by the format's `[native.parquet]` (the format must
  name a native type for each of `Audit::column_types()`, checked when the output opens), and
  keeps no list, no header-to-column renaming and no text parsing. A field the writer adds is a
  column here with no change to this package (`every_audit_column_the_writer_gives_a_row_is_a_column_of_every_data_part`).
- Ledger columns: `position` (u64), `hash` (32 bytes), `prev_hash`, `kind` (code),
  `disposition` (u8), `table` (null unless written), `why` (null when written), `format`
  (id@version), `losses` (list of {field, why} from `TypedRow::losses()`, empty when none),
  `row_sha` (32 bytes, null unless written): sha256 of the written row's canonical typed cells.
  Canonical form: table name, position, then each cell in profile order as type code,
  null flag and value bytes (fixed-width little-endian for numbers and times, length-prefixed
  UTF-8 or bytes otherwise), each field length-prefixed. It is computed from the cells as
  written (after losses), not from the Parquet bytes, so it is the same however rows are packed
  into parts.
- `_raw` columns: `position`, `hash`, `chunk` (u16), `bytes` (binary). An envelope larger than
  one chunk is split over rows; nothing is ever too large for `_raw`.
- A part never mixes formats or tables. A `format` change starts new parts.

**Windows paths.** With a long `<dest>` the path can pass 260 characters (64-hex log folder +
64-hex file name alone are 130). Folder writes go through `kyubi_fs` with the extended-length
form (`\\?\`) on Windows; the output's open check builds the longest possible path for its
settings and refuses to open, in words, if the filesystem cannot take it.

### Manifest v2

`{ version: 2, log, genesis, start: {position, predecessor | evidence | null},
frontier: {next, last_hash}, open: {per table: parts of the open chapter (folder: the one
active part; bucket: one part per batch)}, chapters: {count, head link},
counts: {written, not_sent, refused}, retired: [names], orphans: {count, bytes, oldest},
hold: null | {removal, signed_by, signature, at} }`

- A chapter closes every `chapter_positions` ledger rows (policy), by position, never by receipt
  time. The chapter file (`index/<first>.json`) holds its first and last position, the parts per
  table with sha, rows and position range, and its chain link: a sha over its position range,
  the ledger digest, its counts and the previous chapter's link. The ledger digest is a sha over
  the chapter's ledger rows in position order, every column included, so each written row's
  `row_sha` (and with it the content of every data row) is bound into the chain. The link does
  not cover part names or part bytes, only rows: a merge under the hold keeps every row's cells
  as they were, so `row_sha`, the ledger digest and the link are unchanged, and the rewritten
  chapter file (If-Match) leaves the chain and retention receipts as they were. Outside a hold a
  chapter file is never rewritten.
  The manifest keeps only the open chapter and the head link, so its size does not grow with age (today
  `files` grows until `max_manifest_bytes` stops the output).
- The pending intent that embeds the whole part as base64 in the manifest (`archive.rs:252`) is
  dropped: data files are written first under content names, then the manifest is swapped.

### Commit (one delivered batch)

1. Read the manifest (bounded). Folder: take the lease (`storage.rs:232`). Bucket: no lease
   exists (`lock()` is `None`), so the conditional swap in step 7 is the only guard. If `hold`
   is set, the output goes `held` (below) and writes nothing.
2. Positions below `frontier.next`: the replay check (below); not written again.
3. Positions from `frontier.next`: must start exactly there with `prev_hash == last_hash`, else
   refused ("Archive frontier differs from sealed batch", as today).
4. `Writer::rows` over the whole batch, replayed positions included, so the context reader
   advances exactly as in one pass; only positions at or after the frontier are kept.
5. Per touched table and window, and for `_ledger` and `_raw`:
   - **Folder:** append to the active part (read, digest-checked, rewritten, bounded by
     `file_bytes`) or start a new one; the replaced part goes to `retired` (step 8).
   - **Bucket:** write the batch's rows as one **new, immutable part** per touched table (including
     `_ledger` and `_raw`), split by `file_bytes`. An existing part is never read back or
     rewritten. The open chapter lists these parts; it closes at `chapter_positions`, so the parts
     it lists are bounded by `chapter_positions` × touched tables. Small parts are merged only
     inside the signed hold (Orphans below).
6. Write each new file (folder: `kyubi_fs::save`; bucket: plain PUT). Names are the sha of the
   bytes, so writing the same batch twice writes the same names; the encoder is pinned
   deterministic (fixed writer properties and `created_by`, no wall clock in the file).
7. Swap the manifest: bucket `If-Match` the read ETag, or `If-None-Match: *` for the first;
   folder: save under the lease. Read back and compare, as today. The condition is chosen by a
   "commit point" flag the caller passes to `publish`, not by the name: today it is
   `name == "manifest.json"` (`storage.rs:76`), which `v2/manifest.json` would not match, so
   the v2 swap would go out unconditional.
   There is no after-swap `HEAD` of the parts. It existed only to catch another writer's
   automatic sweep; on a bucket nothing deletes automatically any more, and the one deleter
   (signed removal, below) is fenced by the manifest ETag, so no other reason keeps it.
8. Folder: remove parts listed in `retired` under the lease, then clear them in the next
   manifest. A remove that fails because a reader holds the file open (Windows sharing error at
   `storage.rs:270`) is reported, stays in `retired` and is tried again on a later commit. It
   never stops the output. Bucket: nothing is replaced, so nothing is retired and `retired`
   stays empty; nothing is removed.
9. Orphans (below).
10. `Writer::commit(&batch)`; confirm through the last position, or return
    `Error::Refused { at }` with the refused row already in the ledger, so the host's next batch
    starts at `at + 1 == frontier.next`.

A row over `file_bytes` in its typed table is `refused` with why, never a stalled output (today
it errors at `archive.rs:231` and the output stops). Its `_raw` copy is still written, in chunks.

### Orphans (files no manifest or chapter names)

**Decision: on a bucket Kyubi never deletes a part automatically.** Object storage has no lock;
another writer may be mid-commit and its uploaded parts look exactly like orphans. Every
automatic delete rule (grace, `HEAD` before delete, conditional delete) still leaves a window
between a check and the delete in which a part a writer is about to confirm can go. So:

- **Folder:** the same scan as a bucket's, but it removes unnamed parts while it holds the lease
  (which admits one writer, so no other writer can be mid-commit; no grace is needed). A commit
  does not list the folder: the scan runs at the first commit after the writer opens and then
  every `orphan_scan_s`, a bounded number of pages per commit (`max_list_pages`, and at most
  `max_walk_entries` directory entries read), carried on from its cursor. Between scans a
  commit lists and reads nothing of the archive's age; what it replaced is removed from
  `retired`, and the debris of a killed writer waits for the next scan. The folder listing is
  incremental and never reads a folder whole: each folder is read a few entries at a time in the
  order the filesystem gives them (never sorted), and the folders a page leaves open (one per
  level, at most `max_walk_depth` + 1) are kept for the next page, the token being a handle on
  them. A page reads at most `list_page_keys` files and, in all its folders together, at most
  the commit's `max_walk_entries` less what its earlier pages read (the page stops inside a
  folder when they are spent), so one very wide folder, or a table folder that gains a window
  folder every window, costs a page the same at any age. A token that is not the stopped
  listing's (another listing began, or the writer restarted) begins again from `v2` and says so
  (`Page::restarted`): the scan then drops what its earlier pages counted, so no file is counted
  twice. This is one contract for both stores (written on `Store::list`): a store carries on
  from the token it gave, or begins again and says so. A bucket does the same when it refuses a
  continuation token (`400`: not one it gave, or expired): the listing begins again at the prefix
  once, never an error that repeats. A scan also begins again when the filter of names is rebuilt
  after a merge, so what it counted against the old filter is never set against the new names.
  A folder is opened through `kyubi_fs::PlainDir`, which refuses a link in the same call that
  opens it (unix: `openat` with `O_NOFOLLOW | O_DIRECTORY`; Windows: `CreateFileW` on the
  reparse point itself with list and read-attribute rights, then the handle is checked; a child is
  opened by `NtCreateFile` relative to the parent's handle, so a parent swapped for a junction
  after it was opened is not followed), and is listed, and its children opened,
  through that handle: a link, or on Windows a reparse point that stands for another path (a
  symbolic link, a junction or mount point: the tag name-surrogate bit), is neither entered nor
  listed, and a link swapped in for a folder since it was seen is not followed, with no check
  before the open to be outrun. Other reparse points (a OneDrive
  placeholder, a deduplicated folder) keep their own entries and are listed. It goes no deeper
  than `max_walk_depth` below `v2`.
- **A sweep never fails a delivery.** It runs after the manifest swap, so a folder it cannot read
  (permission denied, a read error) is skipped and counted (`orphans.unreadable`, with the first
  reason in `orphans.unreadable_why`, cut at `max_why_bytes`), and any other failure of the sweep
  (a listing or a removal the store refuses) is kept as `orphans.sweep_failed` in the next
  manifest and tried again at the next scan. The delivery succeeds either way.
- **What names a part during a scan.** The open chapter's parts and `retired` are read from the
  manifest. The closed chapters' parts are kept in a Bloom filter of `named_filter_bytes` (the
  names are already sha256, so their probes are slices of them), filled by walking the chapter
  chain back from the head at most `sweep_chapters` chapters per commit, then grown as chapters
  close, and built again when `chapters.rewritten` changes (a merge). Nothing is removed (or
  counted) until the filter is whole for the manifest's head. Its mistakes go one way: a file it
  holds that no chapter names is kept, never one a chapter names removed. Every file a scan
  keeps because the filter holds it is counted; what that exceeds every name the filter was
  given (a name it held by chance counts as given) is `orphans.kept_unknown`, a floor that is
  never more than the unnamed files there are (the manifest, and the fourth value of `unused_files`; a gauge
  `archive_orphan_kept_unknown` beside the three below): zero when the filter is sized for the
  archive, growing as it fills (a filter so full that it holds every name hides the debris among
  them, which is the floor's cost; size it for the archive).
  Memory is the
  configured size however old the archive; a commit reads at most `sweep_chapters` chapters. A
  filter that fills keeps more debris (reported on a bucket), never deletes a named part. The
  signed removal (below) is the operator's explicit pass and still reads the whole chain.
- **Bucket: list and report only.** The same bounded `list` (`ListObjectsV2`, paged) runs every
  `orphan_scan_s` (policy), not per commit, and carries on from its continuation token so one
  scan never costs more than `max_list_pages` pages a commit. Commits never replace a part on a bucket, so the
  only unnamed parts are those of a lost swap (a writer that uploaded and then lost its `412`, or
  died before its swap). They are counted into the manifest's `orphans` summary: count, bytes, oldest last-modified. The
  output's screen shows "N unused files, X MB, oldest D days" with a Remove action; telemetry
  carries the same three as gauges (`archive_orphan_count`, `archive_orphan_bytes`,
  `archive_orphan_oldest_s`). Nothing is deleted. A folder removes what it finds, so its
  summary is only `kept_unknown` and what was unreadable.
- **Signed removal (bucket).** An explicit operator action, signed like any other approval
  (the signer and signature go into the manifest's `hold`). In order:
  1. **Hold:** swap the manifest `If-Match` its current ETag with `hold` set. From that swap on,
     every Kyubi writer to this path, on every box, is fenced: a writer that read the manifest
     earlier fails its own swap (`412`), re-reads, sees `hold` and goes to the output's existing
     `held` state (`DestinationState::Held`, output-tables.md "Held outputs") with the reason
     "Unused files are being removed by <signer>". A writer that reads the hold first never
     uploads. No writer has to answer; the ETag is the fence.
  2. **Re-read** the held manifest and walk its chapter chain to build the set of named parts.
  3. **List** `v2/` (bounded, same as the scan) and delete only names that are a valid sha file
     under a valid table folder and that no manifest or chapter names. Anything else is
     reported and left.
  4. **Merge (optional, same signed operation):** per chapter and table, parts below
     `file_bytes` are read (digest-checked), merged in position order into new sha-named parts
     up to `file_bytes`, and uploaded. The chapter file (closed: `index/<first>.json` PUT
     `If-Match`; open: the manifest swapped `If-Match`, `hold` kept) is then rewritten to name the
     merged parts instead of their inputs, and the inputs are deleted in this same operation.
     Merged parts carry the same rows with the same cells (only packing changes), so every
     `row_sha`, ledger digest and chain link stays the same; before naming a merged part the
     merge recomputes `row_sha` over its rows against the ledger and stops on any difference.
     Each manifest swap here records its new ETag; the next swap under the hold uses it.
     A kill between the rewrite and the deletes leaves the inputs
     unnamed under a still-set hold; the re-run deletes them in step 3. Merging never happens
     outside a hold.
  5. **Resume:** swap the manifest `If-Match` the ETag of the last swap made under this hold
     (the hold swap itself if no merge swapped the open chapter, else the merge's last swap),
     with `hold` cleared and `orphans` reset to what is left. A removal re-run after a kill
     re-reads the manifest and uses the ETag it reads, after checking `hold` is still its own. Writers leave `held` on their next check, re-read, and every commit
     uploads its parts again from step 6 (sha names, idempotent), so a part deleted while its
     writer was fenced is written again before any manifest can name it.
  A removal that dies part way leaves `hold` set: every writer stays held, the screen says who
  started it and when, and the operator either runs it again or resumes (both signed). A hold
  never expires on its own; an expiry would reopen the window. A hold whose signature does not
  verify keeps the writers held and is said in words (a planted hold costs writing, never
  data).
- Why this is safe: a part is deleted only under a hold, and only if the held manifest does not
  name it. Any manifest that could name it later must be swapped against an ETag read after the
  resume, by a writer that then uploads its parts again before that swap.

### Replay and rebuild check

- Replay (host resends positions below the frontier after a restart): each resent position's
  hash is compared with its ledger row, found in the open chapter or by walking the chapter
  chain back from the head, at most `max_replay_chapters` (policy). A mismatch or a missing
  chapter refuses delivery ("Replay evidence differs").
- **A replay further back than `max_replay_chapters` is held, not failed.** The archive answers
  `Error::Held` with its own plain words ("These records were delivered before and are further
  back than this archive checks a repeat. The output is held until it is started again from a
  later position") and the position in the details for the log; it writes nothing. Over the
  package protocol that is `Outcome::Held { reason, details }` (credentials redacted from both):
  the host shows the output `held` with the reason, checks again after its longest wait and
  counts no failure, outage or restart (kyubi-sink-process `hold`). `Outcome` refuses unknown
  answers, so an older host would read `held` as a protocol error: the package declares the
  `hold` capability, the host sends `holds: true` in `Open` only to a package that declares it, and the
  package answers `held` only to a host that sent it; any other host gets the plain failure with the
  same reason (`a_held_package_answers_the_plain_failure_to_a_host_that_did_not_advertise_held`,
  `the_host_advertises_held_only_to_a_package_that_declares_it`). An older host that does not
  know `hold` at all keeps the name as `Capability::Unknown` (a catch-all, kept and ignored), so it
  loads the package and never advertises `held`: the plain-failure answer is the path it takes
  (`an_unknown_capability_name_is_accepted_and_ignored`,
  `a_package_declaring_an_unknown_capability_is_loaded_without_hold`). The same path carries a
  removal's hold at open and at delivery (tested through the installed package:
  `a_held_archive_reaches_the_host_as_held_over_the_package_wire`; and at the host:
  `kyubi-sink-process/tests/held.rs`).
- **A replayed position whose ledger row is `refused` returns `Error::Refused { at }` again,
  never a confirm.** For a batch that covers one, the check stops at the first refused position
  `at`: positions before it are confirmed through `at - 1` and `Refused { at }` is returned with
  the ledger's why. The host then takes its normal set-aside path
  (`kyubi-sink-process/src/lib.rs:1655`, `refused` at 1910), exactly as the first time. This
  covers a kill after the ledger commit but before the host saved its bookmark. The set-aside of
  the same position twice must land as one entry; a test proves it (Failure below).
- Rebuild check (offline; `tests/readback.py` grown into a tool kept beside the package),
  anchored to retention: it reads `SegmentRetired` records from the evidence log and, for each,
  checks the receipt (range, chapter head link, counts) against the archive. Then it walks
  chapters from the head and checks: every file's sha; per chapter, the ledger digest recomputed
  from the rows of its `_ledger` parts and the link recomputed from it, equal to the stored link,
  and each link to the previous one; ledger positions contiguous from `start` to `frontier`; for
  every position, the sha over its `_raw` bytes equals the ledger hash and `prev_hash` equals
  the hash of the one before; every `written` ledger row has exactly one table row with the same
  position and hash, and `row_sha` recomputed from that table row's cells equals the ledger's
  `row_sha`; no table row lacks a ledger row; counts per disposition equal the manifest's.
  A part swapped for another with a valid sha name but an altered cell fails the `row_sha`
  check, and an altered ledger row fails the link, so data content is held by the chain, not
  only by file names.
- The check never rebuilds the log hash from typed table cells. A `written` row with losses
  (for example text with NUL written as no value, listed in `losses`) is matched to its log
  record by position and hash; the hash is rebuilt from `_raw`, which keeps the bytes as sealed.
  The row's own content is held by `row_sha`, which covers the cells as written, losses
  included.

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

The archive's receipt for `SegmentRetired` is: the range, the chapter head link after the last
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
  `policy.toml` (`max_replay_chapters`, `chapter_positions`, `orphan_scan_s`, `max_list_pages`,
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
- **One-record batches, bucket:** bytes written per batch, counted through the storage seam, are
  ∝ the batch (one new part per touched table, `_ledger` and `_raw` included), never ∝
  `file_bytes` or the archive; the seam records zero reads of existing parts and zero
  overwrites. Total bytes stored, counted by listing, grow linearly in records (asserted at
  1k, 10k, 100k records: bytes per record within a fixed band). Parts in the open chapter never
  exceed `chapter_positions` × touched tables.
- **One-record batches, folder:** each batch rewrites the active parts; the test reports bytes
  written per record, asserts `file_bytes` per batch as the bound, and the shipped `file_bytes`
  default is set from what it shows keeps up with the package's rate (measured, not assumed).
- The package's max batch with `file_bytes` small enough to force part rolls every batch.

Failure (fault-injecting `Destination` seam, folder and bucket)
- Kill after each step of the commit (each file write, manifest swap, removal), with `resume()`
  in use: on restart the host replays from its checkpoint and the archive ends byte-identical
  to an uninterrupted run; no position twice, none missing.
- A format change partway through a log (`readable-row@4` to a next version of the profile with
  one column typed differently): the rows before stay in parts of the old format, the rows after
  are written to new parts (never appended to an old one), every ledger row names its own format
  and the rebuild check holds (`a_format_change_partway_through_a_log_starts_new_parts_and_keeps_every_row`).
- Load: a commit between scans lists nothing and reads no chapter, the same at 400 and at 6,400
  positions; a due scan stays within `max_list_pages` pages and `max_walk_entries` entries and a
  restarted writer reads at most `sweep_chapters` chapters a commit and removes nothing until it
  has read them all (`tests/sweep.rs`, counted through the storage seam: listings, directory
  entries examined, chapter files read). A scan commit reads exactly the configured budget of
  directory entries at a few hundred positions and at several thousand
  (`a_scan_page_reads_the_same_number_of_entries_at_any_archive_age`); one very wide folder and a
  table folder that gains window folders as it is listed cost each page within the bound and keep
  one open folder per level (`storage.rs`). A sweep after a merge keeps every merged part and
  counts (bucket) or removes (folder) only the real orphans
  (`tests/bucket.rs`: the folder case merges as a bucket and lays the archive out as a folder, since a folder commit already replaces parts). The entries are counted where the filesystem hands them over (a counting
  `Dirs` seam under the store), not from the listing's own `visited`, and the two agree. Hostile: a planted link loop, a link or a Windows junction put where a
  folder was, a tree deeper than the bound, a filter that is full and reports no more than the
  unnamed files there are, a scan that loses its place and counts nothing twice, a folder with
  no read permission (skipped and reported; every delivery still succeeds), and a listing that
  fails (reported, never a failed delivery) (`storage.rs`, `tests/sweep.rs`).
- Kill after a ledger commit with a `refused` row, before the host saved: the replay returns
  `Refused { at }` again, the host sets aside once (one entry), the next batch starts at `at + 1`.
- Manifest swap refused (`412`) by a second writer: no confirm; the loser stops with
  "Concurrent archive writer". The v2 manifest PUT carries `If-Match` (asserted on the wire).
- Two writers on one bucket, one paused between its part uploads and its swap, the other
  committing many batches, rolling parts and running orphan scans meanwhile (clock moved past
  any age): the `Destination` seam records zero deletes on the bucket. The scan reports the
  paused writer's parts in `orphans` (count, bytes, oldest) and in the
  three gauges (and nothing else: the other writer's many batches add no unnamed part). The
  paused one's swap fails (`412`), it restarts, re-uploads, swaps and
  confirms; every part its manifest names is present. Same run on a folder: the sweep deletes
  only under the lease, and the paused writer cannot reach its upload without the lease.
- Signed removal on a bucket, with two writers on two hosts: writer A paused after its uploads
  and before its swap, writer B idle. The removal's hold swap succeeds; B's next commit sees
  `hold` and goes `held` with the reason in words, uploading nothing; A's swap fails (`412`),
  it re-reads and goes `held`. The removal deletes A's unnamed parts and
  nothing the held manifest or its chapters name (asserted against the chain). After resume
  both writers leave `held`, A re-uploads its parts, swaps and confirms; the rebuild check
  holds and no position is missing. Also: a removal killed after deleting some parts leaves
  `hold` set and both writers held until a signed re-run or resume; an unsigned or badly signed
  `hold` keeps writers held and is refused in words; a removal whose resume swap gets `412`
  (manifest changed under the hold) stops and reports, never deletes again.
- Merge under the hold on a bucket after 10k one-record batches across several chapters: after
  resume a full listing of `v2/` shows zero parts that no manifest or chapter names (no dead
  parts), every input part is gone, part count per chapter and table is down to
  ⌈bytes / `file_bytes`⌉, chain links and retention receipts are unchanged and the rebuild check
  holds. Killed between a chapter rewrite and its deletes: hold stays set, the re-run leaves
  zero dead parts. A commit attempted during the merge is fenced (`412` or `held`), never
  merged.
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
- Swapped readings part: one cell of one row altered, the part re-encoded, saved under the sha
  of its new bytes and named in its chapter file in place of the original (chapter file and
  manifest otherwise consistent). The rebuild check fails on that row's `row_sha` with the
  position and table in words. The same with the matching `_ledger` row's `row_sha` also
  changed fails on the chapter link.
- Merge under the hold, then resume: the resume swap carries `If-Match` the merge's last
  manifest ETag (asserted on the wire), not the hold's, and succeeds; chain links before and
  after the merge are equal.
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
  pilot store (AWS, MinIO): `If-Match` and `If-None-Match` on PUT are honoured. Nothing relies
  on conditional delete or on listing freshness any more.
- Cost of the bucket decision: no part is ever rewritten, so storage is ∝ records (no retired
  copies), but one-record batches leave many small parts (one per batch per touched table) until
  a signed hold merges them. Reads through the manifest are correct either way; only part count
  and read speed suffer. The only garbage is lost-swap parts, shown by the scan and gauges.
