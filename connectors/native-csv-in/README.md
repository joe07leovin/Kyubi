# CSV files in

A read-only, non-recursive watched folder. Publish complete UTF-8 CSV files with a
header by atomically renaming a temporary non-`.csv` file into place. Keep published
files immutable and retain them for replay. This adapter never renames, removes,
rewrites or marks a source file. Only its private host-provided state is writable.

**may repeat after a crash, never skips**

The source contract has no "sealed through" acknowledgement. The approved interim
handoff stores the preceding batch's file/line positions only on the next `Read`.
Close, EOF and restart leave the last offered rows uncommitted. Restart starts at
the stored positions; replay has byte-identical payloads and source times. Atomic
checked positions and exclusive ownership reuse the existing shared SQL support.
Browse does not own or move collection positions. Corrupt positions replay from
zero rather than skipping data.

Each logical CSV record is one JSON reading on the `rows` channel. The payload
contains `identity: {file, sha256, line}` and `fields`, preserving the field text.
`line` is the physical start line, including quoted multiline records and CRLF.
The full-file digest distinguishes a newly published content version with the same
filename; it is never confused with an already-read version. During a healthy
session, rows below the stored prefix are not emitted again. Files are inspected
again to detect publications, but their already-consumed rows are not re-emitted.

RFC 4180 headers must be nonempty and unique; ragged records, invalid UTF-8 and
invalid configured source-time fields fail the poll rather than becoming an empty
success. Set `timestamp_column` to a field containing integer Unix milliseconds;
leave it empty if no source timestamp exists. All other fields remain strings.
No receive-clock value is substituted for source time.

Only regular `.csv` files are read; symlink candidates are refused. Subdirectories
and other extensions are outside this declared scope. File count, file size, row
count and reply payload limits are explicit in `policy.toml`. Producers must retain
published inputs: there is no upstream deletion acknowledgement in this contract.

Run `docs/tutorials/adapter-native-csv-in.md`. The simulator owns its own temporary
inbox and publishes immutable parts. The shared source suite tests real process
loss, restart, outage evidence and WAL receipts without changing the engine.

## File format as setup data

`extension` (without a dot), one ASCII `delimiter`, `header_row` (one-based CSV
record number; zero means headerless), headerless `columns` (JSON name array),
`timestamp_column` and `time_format` are setup data. Headers may follow published
preamble records. Duplicate/empty headers and rows with the wrong width fail;
quoted multiline values keep their original physical line identity.

Time formats are unix_ms, checked unix_s, RFC3339 or an explicit chrono format.
A format without an offset is explicitly interpreted as UTC, never machine-local
time. Missing optional source time stays absent. File bytes are never changed.
May repeat after a crash, never skips; only a matching sealed-through receipt persists an offer.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
