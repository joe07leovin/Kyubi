# Read published delimited files

Like keeping a bookmark beside each sealed file, this source identifies a row by
file name, exact content hash and physical line. It never changes, renames or removes
an input. May repeat after a crash, never skips: an offered row becomes stored only
when the host confirms that the batch is sealed; restart replays the last unsealed offer.

In Windows PowerShell at the checkout, with Python 3.11+ at your installed path:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-csv-in
& $python tools/build_setup.py -- python crates/kyubi-poll-source/tests/probe.py connectors/native-csv-in/smoke.toml --case native-csv-in
& $python tools/build_setup.py -- cargo test --locked -p native-csv-in --lib
```

The process probe prints PASS after native read/restart checks. Unit examples prove
multiline and headerless records keep their physical line, semicolon `.dat` files
with RFC3339 clocks work, and a header after a preamble works. Fixtures are temporary
and need no credentials or hand-set exports. Full host smoke requires trusted WAL
storage; an overlay refusal must not be bypassed.

Setup data chooses `extension` without a dot, one ASCII `delimiter`, `header_row`
(one-based CSV record; zero means headerless), headerless `columns` as a JSON array,
optional `timestamp_column` and `time_format`. For a headerless semicolon file use:
`extension=dat`, `delimiter=;`, `header_row=0`, `columns=["reading","captured"]`,
`timestamp_column=captured`, `time_format=rfc3339`. A second-record header uses
`header_row=2`. No code change is required.

Time formats are unix_ms, checked unix_s, RFC3339 or a chrono format such as
`%d/%m/%Y %H:%M:%S`. A format without an offset explicitly means UTC. Missing optional
time stays absent; values are exact source strings. Overflow or unrepresentable
submillisecond time is refused. Duplicate/empty headers, inconsistent row width,
invalid times or a removed inbox fail visibly; publish a corrected immutable file
and retry. Changed bytes have a new content identity and are read as a new publication.
The engine still has no sealed-through acknowledgement, so crash repeats remain possible.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
