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

## Site schema and engine profiles

`profiles/*.toml` chooses an existing SQL wire artifact, its source mode and the
publicly documented SELECT grammar. There is no engine-name match in the source.
The compatibility executable composes the default PostgreSQL transport only;
MySQL and SQL Server profiles use those existing wire executables in source mode.
A new engine using an existing wire family is profile data. Only an actually new
wire protocol needs a driver implementation. The profiles' setup defaults are
captured in the installed manifest; the host's entry arguments select source mode.

Setup data declares `table`, `key_column`, `key_type` (positive signed/unsigned
integer), `value_columns` (a JSON array of `{column,type}`), optional `time_column`,
`time_format`, and `key_policy`. Values support json, text, signed, unsigned,
float and boolean; multiple values retain their source column names. Clocks support
unix_ms, unix_s, RFC3339 and explicit chrono formats (naive formats mean UTC).
Unknown/duplicate types or unsafe identifiers fail validation. Templates are reviewed
profile data, not general user SQL; use a SELECT-only database account as before.

The default key rule is strictly increasing, including gaps and a first key other
than 1. `contiguous` explicitly requests the old no-gap policy. Checkpoints move
only on the host's sealed-through receipt; may repeat after a crash, never skips. Immutable rows
must be published in key order and never altered behind the stored position.
Keys must be positive integers representable by the existing u64 cursor. UUID/text
keys are refused; adding opaque durable cursors belongs to the joint source contract
work, not an engine patch in this lane.

Credential purposes come from `credential_purposes` in setup.toml, not field names.
The fixture environment selects source mode for the unchanged process probe's
metadata call too; the adapter-side probe wrapper delegates all assertions and
lifecycle handling to the one existing source probe.

Each engine profile also supplies a distinct package `id` and its qualified
`versions`. `--poll-source --profile <file> --package-manifest <artifact> <hash>
<bytes>` emits the reviewed manifest for that profile. Its bounded original profile
text is captured in the manifest's `--profile-data` entry argument, including setup
defaults and accepted versions. Runtime Describe and version admission use those
captured facts; changing the original file after packaging has no effect. This
permits multiple engine profiles to coexist and a new wire-compatible engine/version
to be data beside the old profile, without an engine registry or a Rust edit.

An optional complete `setup` TOML string in an engine profile can rename credential
reference fields and declare their purposes; the source normalizes those declared
roles only at the driver authentication port. Column names and credentials are
never inferred from one another.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
