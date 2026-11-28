# ADR 0003: WAL storage format and durability

> **Current reading (2026-11-08):** Engine implemented; Windows amendment 0021 and
> RecoveryBudget amendment refine the original Unix/recovery text. Defaults are current owned
> settings, not permission to hardcode historical numbers. The as-built amendment below adds
> bounded compressed blocks and report-by-exception accounting. Automatic retention remains future work.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Accepted (end of M1, 2026-10-29)
- **Date:** 2026-10-29
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

The WAL (`kyubi-wal`) is where "store first" is kept: a reading is
acknowledged only once it is durable, and after a crash the log must come back
exactly as acknowledged, as a valid hash chain. It runs in production on
Linux; developers run it on macOS. ADR 0002 fixes the canonical encoding of an
envelope; this ADR fixes how envelopes are framed into files, synced and
recovered.

## Decision

### Envelope storage form

An envelope is stored as its canonical body followed by its hash:

```
id (u64 BE) | prev_hash (32) | record kind (u8) | record body | hash (32)
```

This is the ADR 0002 hash input without the domain tag, which is the same for
every envelope and would cost 27 bytes per record. An auditor verifies a stored
envelope with `sha256(len-prefixed "\x73elvedge.envelope.v1" â€– bytes[..n-32]) == bytes[n-32..]`.

Every read goes through `Envelope::decode`, which rejects truncated input,
trailing bytes, unknown codes and invalid values, and then rebuilds the
envelope through `Envelope::from_parts`, which checks the stored hash. No code
path turns stored bytes into an `Envelope` without that check. Known-answer
storage bytes are pinned in `kyubi-core/tests/known_answer.rs` and produced
independently by `tools/kat/kat.py`.

### Files

```
<wal dir>/
  LOCK                         exclusive lock; a second writer fails to open
  MANIFEST                     the log id and mode (sealing or import)
  00000000000000000001.seg     segments, named by their first id, zero-padded to 20 digits
  00000000000000052817.seg
  quarantine/                  torn tails, as <UTC yyyymmddThhmmss.mmmZ>-<first id>.torn
```

Every structure starts with 4 magic bytes and a version byte, and carries a
CRC-32C (Castagnoli) of all its other fields except the magic. Integers are
big-endian.

- **Manifest** (`MANIFEST`, written once when the log is created):

  | Field | Size |
  |---|---|
  | magic `SWLM` | 4 |
  | version `1` | 1 |
  | mode: Sealing `1`, Import `2` | 1 |
  | log id length | 2 (`u16`) |
  | log id, UTF-8 text form `<edge>/<kind>` | variable |
  | CRC-32C | 4 |

  The file is exactly one manifest; trailing bytes are an error.

- **Segment header** (first 81 bytes of every segment):

  | Field | Size |
  |---|---|
  | magic `SWLS` | 4 |
  | version `1` | 1 |
  | log fingerprint: the log's genesis hash | 32 |
  | first id | 8 (`u64`) |
  | `prev_hash` the first id links to | 32 |
  | CRC-32C | 4 |

  The fingerprint identifies the log, so a segment copied from another log is
  recognised on its own.

- **Frame** (one per envelope, back to back after the header):

  | Field | Size |
  |---|---|
  | magic `SWLF` | 4 |
  | version `1` | 1 |
  | payload length | 4 (`u32`), at most 16 MiB |
  | CRC-32C over version, length and payload | 4 |
  | payload: the envelope storage form | variable |

  Reading a frame has three outcomes, which recovery depends on:
  **complete** (CRC passes and the payload decodes and passes its hash
  check); **incomplete** (the bytes end before the frame does, and everything
  present is consistent with a valid frame: what a torn write looks like);
  or **invalid** (wrong magic, version, oversized length, CRC mismatch, or a
  payload that passes its CRC but is not a valid envelope, which means it was
  written that way). A writer never produces a frame a reader would reject:
  an envelope larger than the maximum is refused before anything is written.

The expected bytes of one frame, one segment header and one manifest are
pinned in `kyubi-wal/tests/known_answer.rs` and produced independently by
`tools/kat/kat.py`.

### Appending

- `LogStore::append` is all or nothing. The whole batch is encoded into one
  buffer, written with one write, then synced. A batch never spans segments;
  the writer rolls over first if the batch would not fit.
- Sync is `fdatasync` on Linux and the full flush (`F_FULLFSYNC`) on macOS, so
  durability tests on developer machines are meaningful. Both come from
  Rust's `File::sync_data` (verified in the standard library source of the
  pinned toolchain), so the WAL contains no `unsafe` code. Directory sync
  works the same way and was verified on APFS.
- **A failed write is undone and is not fatal.** If a write fails, fully or
  partly, including disk full (`ENOSPC`), the segment is truncated back to its
  last durable length and the error is returned. Nothing is acknowledged, and
  the segment keeps accepting writes; disk full is back-pressure. The
  truncation is not synced: if unsynced bytes survive a crash anyway, they
  are a torn tail, which recovery handles. If the truncation itself fails,
  that is fatal.
- **A failed sync is fatal.** If `sync_data` on a segment, or the sync of a
  directory, fails:
  - it is **never retried**,
  - the batch is **never acknowledged**,
  - the WAL **stops accepting writes** (the segment is poisoned and refuses
    every later write without touching the file),
  - a **critical alarm** is raised,
  - recovery is **only by reopening** the WAL, which verifies every frame and
    the whole chain.

  Nothing is truncated or rewritten after a failed sync either. This is the
  PostgreSQL "fsyncgate" lesson (2018): after a failed `fsync`, Linux may
  drop the dirty pages and clear the error, so a retry can report success for
  data that never reached the disk. Only a reopen, which reads back what is
  actually on disk, can be trusted.
- The head visible to readers advances only after a successful sync, so a
  reader never sees an unsynced or partial batch.

### Batching

A batch is flushed when it reaches **1024 records, 1 MiB, or 100 ms** since
its first record, whichever comes first. All three are configurable.

- `append` rejects a batch above the record limit or the byte limit (framed
  bytes) with an error, writing nothing.
- The time limit is applied by the `Batcher` in front of the writer, which
  the pipeline drives (M4). A record that alone exceeds the byte limit can
  never be stored; the `Batcher` returns it as an error instead of dropping
  it, so the caller reports it.
- A batch never spans segments: the writer rolls over to a new segment first
  if the batch would not fit (unless the current segment is empty).

### Segments

- Rollover at `max_segment_bytes` (default 64 MiB).
- A new segment is created under a temporary name (`<first id>.seg.tmp`), its
  header is written and synced, it is renamed to its final name, and then the
  **directory is synced**. The directory is also synced after any other
  create or rename in the WAL directory, so a segment's existence survives a
  crash.
  - A failed header sync or directory sync is fatal, as above.
  - A failed rename removes the temporary file and returns an error; the
    current segment stays open, nothing was acknowledged, and creation may be
    retried.
  - A temporary file never holds acknowledged data (frames are only written
    after the rename), so recovery deletes any it finds.
- Sealed segments are read-only; the open/sealed distinction is a typestate in
  the code.

### Recovery on open

The writer's open runs these steps in order and stops at the first failure.
Steps 1 to 5 change nothing on disk except creating the directory, the lock
file and, for a new log, the manifest; every repair is in step 6.

1. **Storage check.** The file system type is read (`/proc/self/mountinfo` on
   Linux, `statfs` on macOS). Only ext4, xfs, btrfs, zfs and apfs are trusted
   with durability. Anything else (nfs, smb, fuse, tmpfs, overlay, unknown) is
   refused unless `allow_unsafe_storage` is set, in which case the WAL opens
   with a warning.
2. **Lock.** The exclusive lock (`LOCK`, `flock`) is taken **before any
   repair**: before temporary files are deleted, before quarantining, before
   truncating. A second writer is refused.
3. **Manifest.** Created atomically for a new log. Otherwise it must name the
   configured `LogId` and mode; a mismatch is a configuration error (no
   alarm). Segments without a manifest are corruption.
4. **Scan, read-only.** Every segment header (fingerprint, first id matching
   the file name, contiguous with the previous segment, linked to its last
   hash), every frame (through `Envelope::decode`) and the whole chain are
   verified.
   - **As built (audit N11):** within one process, a later open of the same log
     (the rules runtime, the screens and the writer each open it at a start)
     takes up what an earlier open in that process verified and verifies only
     the frames after it, when the segment files still match it (the same
     segments, sealed ones at their verified length, the last at least as
     long); anything else is verified in full. A new process verifies the whole
     log, as before, and `kyubi verify` always does. Only the operating
     system's storage is remembered. Change inside the verified prefix with
     the length kept is not seen by a later open in the same process; every
     read still checks each frame's CRC and hash.
   - **A torn tail is accepted only at the end of the last segment**, and only
     if it is at most `max_batch_bytes`: an incomplete frame, or one whose
     magic, version, length or CRC is wrong. Such bytes were never
     acknowledged, because an append returns only after sync.
   - Whole, valid frames before the cut are kept, even if their batch was
     never acknowledged (see "Delivery guarantee" below).
   - **Anything else is fatal** with a typed error naming the segment and
     offset (or the chain index and id) and a **critical alarm**: damage in an
     earlier segment, a frame that passes its CRC but is not a valid envelope
     (written that way, not torn), an unreadable tail longer than one batch, a
     missing or foreign segment, a broken chain.
5. **Acknowledged head.** If `ACKED` exists, the recovered log must contain
   its id with its hash. If recovery would end below it, or the envelope at
   that id differs, the open is refused **before any repair** and an
   `AcknowledgedDataLost` critical alarm is raised.
6. **Repair.** Leftover temporary files are deleted and the directory synced.
   A torn tail is copied to `quarantine/<UTC timestamp>-<segment>.torn`, the
   copy and the quarantine directory are synced, a warning is logged and a
   `TornTailQuarantined` warning alarm raised; only then is the segment
   truncated and synced. Nothing is silently destroyed.

The **startup log** (info level, `WAL opened`) records the directory, file
system, whether it is trusted, the `LogId`, the mode (sealing or import), the
duration, the number of records verified, the number of segments and the
head.

Full verification on every open is accepted for v1. Startup time grows with
the log; a later version may verify sealed segments by footer.

### Delivery guarantee

A batch is written with one write and synced with one sync. If the process
crashes, or a sync fails, after the write but before `append` returns, some
or all of the batch's frames may be complete on disk. Recovery keeps every
complete, valid frame, because it cannot tell an unacknowledged frame from
an acknowledged one.

- **Sealing mode is at-least-once.** A caller that did not get an
  acknowledgement and appends the same readings again stores them twice,
  under new ids.
- **Import mode is exactly-once in effect**, because a re-sent envelope with
  the same id and hash is a no-op (ADR 0004).
- Making sealing mode deduplicate needs a source message id stored in each
  reading, which is a field in the canonical encoding. That is ADR 0005's
  open question 3 (and ADR 0006's source quality), to be decided at M1 step 8
  before the first real data, when encoding v1 can still change.

### Writer

- One writer per log, holding the lock. File I/O runs on Tokio's blocking
  pool; the async `LogStore` methods wait for it.
- Readers see only **published** state, which advances after a batch's sync:
  the head, each segment's durable length, and the sparse index.
- A non-fatal failure (a failed or partial write, disk full, a failed rename
  while creating a segment) returns an error; nothing is acknowledged and
  the next batch is attempted normally. A fatal failure raises one
  `DurabilityLost` critical alarm and stops writes, as above.
- Sealing (`LogStore::append`) and import (`LogImport::import`) share one
  write path: frame, roll over if needed, one write, one sync, publish.

### Import mode

`WalWriter<Importing>` applies the import rules of ADR 0004 through
`plan_import`, with stored hashes for any re-sent ids read back from disk
(through `Envelope::decode`, so they are hash-checked too).

- **Re-sends are no-ops.** Envelopes at or below the head whose hash equals
  the stored one are counted as already present and not written again.
- **Forks are rejected.** A different hash at a stored id rejects the whole
  batch, writes nothing, logs an error naming the log, id and both hashes,
  and raises a critical `Fork` alarm. The WAL keeps accepting imports: the
  fault is the sender's, not local storage's.
- **A receipt is never returned before `ACKED` is synced.** After the new
  envelopes are durable, `ACKED` is rewritten with the new head (created,
  written, synced, renamed, directory synced), and only then is the receipt
  returned. This also applies to a batch that was entirely a re-send, if
  `ACKED` is behind. If `ACKED` cannot be recorded there is no receipt: a
  failed rename returns an error (the sender retries, which is a no-op that
  records `ACKED`), and a failed sync is fatal as for any sync.
- **Crash between the frames' sync and `ACKED`.** The frames survive
  recovery; `ACKED` is behind, never ahead, so the open succeeds. The sender
  had no receipt and re-sends; the re-send is a no-op that records `ACKED`
  and returns the receipt. Nothing is stored twice.

### Acknowledged head

`ACKED` holds the last head known to have been acknowledged, outside the
segments (magic `SWLA`, version, log fingerprint, id, hash, CRC; 81 bytes).
It is replaced atomically (temporary name, sync, rename, directory sync) and
only ever with a head that is already durable in the log. It protects against
recovery silently losing acknowledged data: a truncated or deleted tail, or a
rewritten one. Edge retention reuses it for the cloud's acknowledgement
(ADR 0004).

**When it is written.** After a successful append, once **10 batches** or
**1 s** have passed since it was last written, whichever comes first (both
configurable); on a periodic `tick` so it stays bounded when appends stop; on
**clean shutdown** (`close`); and **before any head is reported outside the
WAL**, such as an import receipt (step 6) or the head served by the API.
It is only ever written with a head whose batch has been synced, so it is
**never ahead of durable data**. The interval is measured with the configured
clock; if that clock goes backwards, the interval counts as elapsed, so
`ACKED` is written early, never late.

**Failures.** A failed rename of `ACKED` is logged and retried after the next
batch. A failed sync of `ACKED` is fatal like any other failed sync: the
batch whose append triggered it is already durable and is acknowledged, but
the WAL stops accepting writes and raises a `DurabilityLost` alarm.

**The unprotected window.** Between a batch's sync and the next `ACKED`
write (at most 10 batches or 1 s, or until shutdown or the next head
reported outside), those batches are acknowledged but not yet recorded in
`ACKED`. If storage silently lost or rewrote exactly that tail, recovery
would find a shorter, valid chain and could not tell. The window is bounded
by the configuration; shrinking it costs one extra file sync, rename and
directory sync per write. Heads reported outside the WAL are always covered,
so a consumer's bookmark (ADR 0002, ADR 0004) never points into the window.

### Reading alongside the writer

Readers take **no lock** and never repair anything. They serve **nothing
beyond the durable head**:

- **In the writer's process** (`WalWriter::reader`), the writer publishes its
  durable state through a watch channel after each successful sync: the
  head, each segment's durable length, the sparse index and the `ACKED`
  head. A batch whose bytes are written but not yet synced is invisible.
- **In another process** (`WalReader::open_detached`), the reader verifies
  the directory once on open (manifest, segments, chain, leaving out a torn
  tail), then serves only up to the head in `ACKED`. It re-reads `ACKED` on
  each call and picks up segments created since, so it follows the writer
  with a lag of at most the `ACKED` window.

Every row is read through one verified path: segments are read in chunks,
every frame goes through `read_frame` (magic, version, length, CRC, then
`Envelope::decode` and `Envelope::from_parts`, so the hash is checked),
consecutive envelopes must be linked (across segments too, through each
segment header), and the envelope at the head must have the head's hash.

- `rows_since(since, limit)` uses the sparse index to start near `since`
  and returns at most `limit` rows with ids strictly after it, in order. A
  bookmark at or beyond the head returns nothing.
- `head()` returns the durable head (id and hash); `acked_head()` returns the
  head in `ACKED`, which may trail it by the unprotected window. Outputs
  serve `acked_head()` (see "Serving outside the WAL").
- **Damage is never skipped.** A read that reaches a damaged frame fails as a
  whole and raises an alarm (`Corruption` for damaged bytes, including a
  failed hash check; `ChainBroken` for valid envelopes that do not chain).
  Rows before the damage can still be read. Repeats are collapsed by the
  alarm adapter (ADR 0004).
- A reader that stops in the middle of a segment and resumes after that
  segment has been sealed continues into the next one: each call reads from
  a fresh snapshot.
- `WalReader` is cheap to clone (one `Arc`), `Send` and `Sync`. It also
  implements `LogReplay` for in-order replay.

### Serving outside the WAL (decided)

Anything that reports log data outside the process serves **only up to the
head in `ACKED`**, never the durable head beyond it:

- the read-only API (M3) returns `acked_head()` with every response, and rows
  only up to it;
- Kyubi Host (M6, ADR 0006) publishes records only up to it.

Neither writes `ACKED`: outputs stay **off the write path**. The cost is
latency: what they serve may trail the durable head by the `ACKED` window
(at most 10 batches or 1 s by default). In exchange, no head or row reported
outside the WAL can be lost by a recovery, because `ACKED` is checked on
every open. Import receipts are the exception that writes `ACKED`, because
the import writer is already on the write path (see "Import mode").

### Defaults

| Setting | Default |
|---|---|
| `max_segment_bytes` | 64 MiB |
| `max_batch_records` | 1024 |
| `max_batch_bytes` | 1 MiB |
| `max_batch_wait` | 100 ms |
| `index_stride` (frames per sparse index entry) | 4096 |

All are configurable through the WAL config builder.

## Consequences

- Stored bytes are the hash input, so the log can be audited without Kyubi.
- A crash loses at most the batch that was not yet acknowledged, and its bytes
  are kept in quarantine.
- Corruption is never repaired automatically beyond one torn batch; it stops
  Kyubi for a human to inspect.
- Every append costs one sync; throughput comes from batching, bounded by the
  100 ms wait.
- macOS full flush is slower than Linux `fdatasync`; that only affects
  developer machines.
- Size, measured (overnight run on `opc-plc`, 2026-11-01): 26 MB for
  126,814 records, about 205 bytes per record (three channels, one value a
  second each). A later idea, not decided: compress a segment once it is
  sealed (zstd, whole file, a new magic), keeping each envelope's canonical
  bytes inside, so the hash chain and the audit without Kyubi still
  work after decompression; the open segment stays raw.

## Rename note (2026-10-29)

With the project rename (note at the top), the file magics changed to
`SWLF`, `SWLS`, `SWLM` and `SWLA` ("Kyubi WAL"), together with the
domain tags (ADR 0002, amendment 4). Formats, lengths and versions are unchanged. No real data
existed.


## Windows amendment (2026-11-03)

Native Windows uses the same WAL format, full file flushes, positional I/O and
exclusive locks. Namespace publication and filesystem detection differ from
Unix: see [ADR 0021](0021-native-windows-storage.md) for write-through replacement,
local NTFS detection and the explicit power-loss qualification limits. The
Unix-specific statements above describe the original Linux/macOS implementation.

### Recovery allowance after tuning changes (2026-11-06)

A tail larger than today's configured batch allowance does not prove that the
previous writer exceeded its own allowance or that the bytes are corrupt.
Opening now returns RecoveryBudget without repair, truncation or a corruption
alarm. Original bytes remain untouched. The operator must review the prior
writer allowance and explicitly reopen with a sufficient budget. Existing CRC,
hash, chain and acknowledged-head checks remain mandatory; raising a budget
never bypasses them. No storage bytes or version codes change.


## As built: compressed blocks and accounted reporting (2026-11-25)

Segments retain their existing framing, sparse index and hash chain. Each eligible canonical
record is compressed into an independent Zstandard block (`StorageCompressed/1`) **before**
the existing record encryption; the envelope seal covers exactly those stored bytes. This is
block compression inside segments, not a whole-file compressed stream. Seeking needs only one
bounded frame. Incompressible/small records stay uncompressed. Compression level belongs to
`storage.compression_level` in the owned host defaults. Import and deterministic rules logs
keep their original sealed bytes. Old uncompressed segments still read alongside new blocks.

A block declares its exact expanded length, bounded by the existing frame format. Readers
verify CRC and envelope seal before expansion, reject malformed/nested/oversized blocks, and
keep original bytes/hash when opening a logical view. Configured batch limits apply before
compression as well as to the stored frames; precompressed inputs cannot bypass them. Missing
keys still fail closed. Independent blocks trade compression ratio for bounded random access
and existing crash recovery, encryption and replication guarantees.

At the collector's sole sealing boundary, `reporting.toml` beside the site configuration layers
over the owned reporting pack defaults. Absolute and percent bands combine as the larger
threshold; zero/zero retains every value change. Absolute bands name their engineering unit;
conversions come only from an explicitly selected unit pack. The policy, its effective overrides
and used conversion factors are sealed as `ReportingPolicy/1` and named by digest in receipts.
Settings activate on a new collector run; no unreviewed live policy replacement is implied.

The first value, value outside the band, quality/status/encoding change, or elapsed heartbeat
is a full reading. Repeats receive `FoldedReadings/1` evidence: baseline reference, received
message count, receive span/run, sender identities when supplied, policy digest and exact last
observation. A receipt is sealed at each affected point's batch boundary **before** the source
position is acknowledged. Counts never exist only in an acknowledged RAM buffer. Comparison
state commits only after append succeeds; restart, gaps, backfill and clock regression begin
new baselines. State/decode/batch limits conservatively retain full inputs and warn once.

History consumers retain actual changes and heartbeat readings, not invented intermediate
samples. Evidence consumers retain the count receipts. Current-value consumers and independent
command readback use the receipt's **exact newly received observation**, with the receipt's own
position/hash; they never confirm a command from the old baseline. Recovery membership and its
recent cache also recognize this exact last observation after disk reopen; neither invents
source-time/value keys for discarded intermediate inputs. Later history collection can retain
full details for values previously represented only by a count. SQL profiles classify their
history statement positions explicitly, leaving evidence/current/context writes intact.

Folding is a deliberate lossy sampling policy for values inside a nonzero band; counts are
lossless accounting, not a reconstruction of those values or their individual timestamps.
One receipt per point per batch, retained sender IDs and independent compression blocks limit
savings at low batch occupancy. There is no mutable rewrite of earlier sealed evidence.
See [Store changes while accounting for every input](../tutorials/store-changes.md).
