# Read an existing SQL table

Like a bookmark in a published ledger, this source reads immutable rows after the
stored key. It never writes a source table. May repeat after a crash, never skips:
only the host's sealed-through receipt stores the last offered position; Close, EOF and
restart do not seal an offer. Every payload identifies the source table and key.

In Windows PowerShell at the checkout, using your installed Python 3.11+ path:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-sql-in -p native-mysql -p native-sqlserver
& $python tools/build_setup.py -- python crates/kyubi-poll-source/tests/probe.py connectors/native-sql-in/smoke.toml --case native-sql-in-postgres
& $python tools/build_setup.py -- python crates/kyubi-poll-source/tests/probe.py connectors/native-sql-in/smoke.toml --case native-sql-in-mysql
& $python tools/build_setup.py -- python crates/kyubi-poll-source/tests/probe.py connectors/native-sql-in/smoke.toml --case native-sql-in-sqlserver
```

Each probe prints PASS after native read/restart/private-position checks. Credentials
come from the case data; no hand-set exports are required. The adapter wrapper supplies
the case environment to metadata too, then delegates to the unchanged shared probe.
A full host smoke also needs trusted WAL storage; overlay is correctly refused.

Choose an engine's data file under `connectors/native-sql-in/profiles`. It selects
an existing wire executable and SELECT grammar; there is no engine-name match in
the reader. Packaging captures the profile's defaults in the manifest; its entry
arguments select source mode. Use a SELECT-only account. Profile templates are
reviewed SQL data, never arbitrary operator queries or mutation instructions.

Setup defines the table, key column/type, value columns/types, optional clock column
and clock format. For example, `key_column=event_number`, `value_columns` as
`[{"column":"temperature","type":"signed"},{"column":"running","type":"boolean"}]`,
`time_column=captured_at`, `time_format=rfc3339`. No source column name is fixed in
Rust. Types are json, text, signed, unsigned, float, boolean; clocks are unix_ms,
checked unix_s, RFC3339 or an explicit chrono format (naive means UTC). SQL Server's
profile uses lossless float conversion style 3. Credential purposes are declared
in setup.toml, not guessed from field names.

Keys are positive signed/unsigned integers supported by the existing durable cursor.
Gaps and a first key other than 1 are valid by default; `key_policy=contiguous`
explicitly selects the no-gap rule. Rows must be immutable and published in key order.
UUID/text cursors are not implemented; they are refused rather than fabricated.

Run the data-schema and gap examples without a database:

```powershell
& $python tools/build_setup.py -- cargo test --locked -p native-sql-in --lib
```

Expect the renamed multi-column and increasing-key tests to pass. A duplicate,
backwards key, invalid JSON/type, missing clock, SQL refusal or disconnected server
fails visibly before an offer can move the stored position. The engine contract
still lacks a sealed-through acknowledgement; repeating after a crash is allowed.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
