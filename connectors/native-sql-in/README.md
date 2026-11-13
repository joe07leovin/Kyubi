# SQL polling in

Read-only PostgreSQL, MySQL and SQL Server event-table polling. This package reuses
Batch 1's native connection drivers and the shared SQL support; it does not copy a
driver, create a table, update a row, or acknowledge anything on the database.
Use a SELECT-only database identity. Credentials are `env:NAME` references.

**may repeat after a crash, never skips**

The source contract has no "sealed through" acknowledgement. The approved interim
handoff stores the previous batch's position only on the next `Read`. Closing,
EOF, a failed reply, and process restart do not commit the last offered batch.
Restart re-queries from the stored position, repeating the uncommitted prefix.
Position files reuse the existing atomic, checked format and exclusive file lease
in the host-provided private adapter directory. Corrupt positions replay from the
beginning, never jump ahead. A Browse session does not own or move a cursor.

## Supported input

Declare an immutable append log with these columns:

- `id`: positive contiguous integer primary key, starting at 1. Keys become visible
  in that order. A missing key or out-of-order result fails the poll without
  advancing: an ordinary auto-increment table with rolled-back holes needs an
  upstream append-log view/table that satisfies this contract.
- `value`: non-null UTF-8 JSON text (PostgreSQL TEXT, MySQL LONGTEXT, SQL Server
  NVARCHAR(MAX)). Its exact text is preserved as `value_json`, not numerically coerced.
- `source_time_ms`: nullable integer Unix milliseconds. NULL remains unavailable;
  the adapter never invents source time.

Keep rows immutable and retain them for replay. Each reading is a JSON object with
`identity: {table, key}`, `value_json`, and `source_time_ms`; the source clock is also
carried in the native source-time field. One connection selects one table/channel.
Only unqualified ASCII table identifiers are admitted. No arbitrary SQL is accepted.

Initial declared releases are exactly PostgreSQL 16.4, MySQL 8.4.3, and SQL Server
16.0.4165.4 (the pinned 2022 CU16 fixture). The actual server reports the version;
unlisted releases are refused. TLS is verified unless explicit isolated-fixture
plaintext is selected. Poll row/byte/time bounds live in `policy.toml`.

Run the tutorial in `docs/tutorials/adapter-native-sql-in.md`. `smoke.toml` has three
loopback cases and three pinned real-server cases. The loopback cases reuse Batch
1's protocol simulators and reject non-SELECT polling commands. Real-server
fixtures create their own input table and a SELECT-only `source_reader` account;
only the fixture, never the adapter, seeds it.
