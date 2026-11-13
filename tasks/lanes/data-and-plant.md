# Lane: data and plant
Branch: `adapters/databases-out`

## Batch 1 — databases out (WANT 2a3a7)
Status: BUILT
All five are destinations on the sink contract. One row per sealed record; per-key order kept;
a record counts as sent only after the database confirms the commit; a resend after a restart
must not create a second row (use the log identity and position as the key).
Shared crate allowed: `crates/kyubi-sql-sink` for what the three SQL packages share (batching,
the idempotent key, table set-up); the SQL dialect and driver stay in each package.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | PostgreSQL (TimescaleDB as a declared shape) | `native-postgres` | `postgres`, exact tag |
| 2 | MySQL | `native-mysql` | `mysql`, exact tag |
| 3 | SQL Server | `native-sqlserver` | `mcr.microsoft.com/mssql/server`, exact tag |
| 4 | InfluxDB (line protocol over HTTP, v2 API) | `native-influxdb` | `influxdb`, exact tag |
| 5 | REST / webhook (HTTP POST, 2xx = confirmed) | `native-webhook` | none; loopback only |

## Result
1. PostgreSQL: shared transactional sink + native driver; PostgreSQL 16 ordinary-table and TimescaleDB ordinary-table shapes, loopback protocol simulator, pinned postgres:16.4 smoke, tutorial. Four local checks and real-server exact readback/replay PASS.
2. MySQL: native MySQL 8.4 driver, InnoDB transaction and binary composite replay key, loopback simulator, pinned mysql:8.4.3 smoke, tutorial. Four local checks and real-server exact readback/replay PASS.
3. SQL Server: TDS driver, serializable key-range insertion and exact replay check, 2022/16.x metadata, loopback simulator, pinned 2022-CU16-ubuntu-22.04 smoke, tutorial. Four local checks PASS; real-server image pull denied (Forbidden).
4. InfluxDB: v2 HTTP line protocol, stable point identity and exact evidence; infinite-retention bucket required, no invented peer release. Loopback, pinned influxdb:2.7.11 smoke, tutorial. Four local checks and real-server exact readback/replay PASS.
5. Webhook: serial HTTP POST, stable Idempotency-Key, 2xx confirmation only, verified TLS/no redirects; receiver must durably deduplicate. Loopback and tutorial. Four local checks PASS. Reuses HTTP transport helpers with InfluxDB.
Validation: build preflight, cargo fmt --check, scoped all-targets Clippy -D warnings PASS; 24 targeted tests PASS (including four shared SQL transaction tests). Five loopback tutorial probes PASS. Three real-server probes independently observed exactly three unchanged records after reconnect/replay. New dependencies audited: permissive licences, no GPL-family code. One commit per adapter, no engine changes.
Could not run here:
- All five unchanged installed_sink_shared_contract tests fail before delivery at kyubi-sink-process/src/conformance.rs:256: UnsafeStorage, filesystem overlay. They remain unchanged and enabled; final targeted run explicitly filtered those five after the full scoped attempt established the blocker.
- PostgreSQL short/deep normal CLI smoke builds successfully but fails while opening mapping-history on overlay. Other CLI smoke runs are not claimed; their declarations/images validate. Full WAL/outage/replica smoke requires trusted local storage on the reviewer machine.
- SQL Server real-server pull returned Forbidden for mcr.microsoft.com/mssql/server:2022-CU16-ubuntu-22.04. Simulator handshake, version refusal, replay, missing/lost acknowledgement checks pass.
- GitHub API read returned Forbidden. Branch push/PR outcome is reported in the setup chat; no merge or main push is authorized.

## Batch 2 — three more ways in (owner decision 2026-11-13: ten in, ten out)
Status: BUILT (branch `adapters/sql-rest-csv-in`)
All three are sources on the source contract, polled. Every poll that fails is reported as
loss; a row or line is read once (keep the position the way the templates do); values keep
the time the far side gives them where it gives one. Read-only: never write to the far side.
A batch of three, not five, to reach the round number.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | SQL polling in (PostgreSQL, MySQL, SQL Server; reuse the batch 1 drivers and shared crate) | `native-sql-in` | the batch 1 images |
| 2 | REST poll in (HTTP GET, JSON, one value per declared path) | `native-rest-in` | none; loopback only |
| 3 | CSV files in (a watched folder, one row per reading, a file is read once) | `native-csv-in` | none; a temp folder |

## Batch 2 Result
1.
2.
3.
Could not run here:

## Batch 3 — plant protocols in (WANT "Target, In, plant"; owner decision 2026-11-13)
Status: BRIEF
Branch: `adapters/plant-protocols-in`, made from origin/main (it needs nothing from batches 1-2).
Five sources on the source contract, each a copy of `template-source`. Read-only: never write,
command, acknowledge an alarm or change a device. Polled ones report every failed poll as loss;
event ones report a lost session as loss. Keep the device's own time and quality where the
protocol carries them. Points and Browse through Setup where the protocol can list them.
Clean-room: written from the public specification or openly published descriptions; no GPL /
LGPL code or dependency, no vendor SDK. State in each README which document it follows and
which parts of the protocol are NOT implemented. Version labels: only what the code speaks.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | SNMP poll in (v2c; v3 authPriv if it fits, else say not implemented) | `native-snmp` | a pinned snmpd image |
| 2 | MTConnect in (HTTP agent: probe, current, sample with sequence gaps as loss) | `native-mtconnect` | a pinned MTConnect agent image |
| 3 | BACnet/IP in (Who-Is / I-Am, ReadProperty, ReadPropertyMultiple; COV optional) | `native-bacnet` | a pinned permissive-licence simulator image, else loopback only |
| 4 | DNP3 in (outstation polling over TCP: integrity and event polls, time and flags kept) | `native-dnp3` | a pinned permissive-licence outstation simulator, else loopback only |
| 5 | Mitsubishi MC protocol in (SLMP 3E binary over TCP, device memory words and bits) | `native-melsec-mc` | none; loopback only |

## Batch 3 Result
1.
2.
3.
4.
5.
Could not run here:

## Review

### Batch 1 — reviewed 2026-11-13 on the laptop: REDO, not merged (branch at 1b84ec4)
Passed here: fmt; clippy on the six crates; 29 tests including `installed_sink_shared_contract`
for all five on real storage (the tests the cloud could not run); loopback smoke for all five
at both depths; real PostgreSQL 16.4, MySQL 8.4.3 and InfluxDB 2.7.11 in Docker at both depths.
Every file is inside the lane's folders; one shared crate, no copied driver; libraries are
MIT / Apache. Volumes 3 -> 3, no containers left.
Fixes before merge:
1. SQL Server has never run against a real server and cannot: the fixture's probe passes both
   `-h -1` and `-y 0` to sqlcmd, which answers "The -h and the -y 0 options are mutually
   exclusive", so `native-sqlserver-server` fails with "deadline elapsed" (the server itself is
   ready in about 20 s). Fix the probe / observe / initialize commands, then the case must PASS;
   the reviewer re-runs it.
2. A smoke case must run with no hand-set variables. Today `run.py --case native-postgres` (and
   mysql, sqlserver, influxdb, webhook) fails with "credential reference env:KYUBI_DATABASE_USER:
   credential unavailable" until five variables are exported; merged as is, the full smoke run
   would go red. Supply the fixture values from the case's own data, the way the existing Kafka
   and MQTT cases get theirs.
3. Tutorials: the five pages are one text with the name swapped (the InfluxDB and webhook pages
   talk about SQL table permissions). One page per adapter about that adapter, exact Windows
   commands as in the 018 tutorial, and nothing a reader has to guess.
4. Readable shape (owner decision 2026-11-13: "what's the use of a non-queryable db"). All five
   store each record as one sealed blob keyed by log and position; InfluxDB writes every point
   at timestamp zero. Keep that as the evidence, and add a second declared shape, on by default,
   with readable columns: source time, point, value (typed), quality, and whatever neutral
   context the record already carries (asset, kind, measure, unit, sort), each row pointing back
   at its evidence by log and position. InfluxDB points use the source time. The webhook sends
   the same readable fields as JSON. A plain query for one point over a time range must return
   rows in the tutorial and in a test. Same record twice still gives one row. No engine edits;
   if a context field is not in the record the adapter receives, leave the column out and say
   so in Result rather than inventing it.

### Batch 2 — reviewed 2026-11-13 on the laptop: REDO, not merged (branch at 3cc8471)
Passed here: fmt; clippy on the three new crates and the batch 1 crates it extended; 33 tests
including the batch 1 sink contracts again; REST in loopback smoke at both depths. Built on
batch 1 with no copied driver; follows "may repeat, never skips".
Fixes before merge:
1. The shared source contract has passed nowhere. `installed_shared_source_contract` fails on
   Windows for all three: CSV in and SQL in panic at source_qualification.rs:98 (the simulator
   line is not "READY ..."), REST in panics at :92 with "The filename, directory name, or volume
   label syntax is incorrect" (os error 123) when starting its simulator. The cloud could not
   run it (overlay). It must pass on Windows before review continues.
2. That harness (crates/kyubi-sql-sink/src/source_qualification.rs) is a second way of
   installing and qualifying a source, and REST in and CSV in now depend on a SQL crate to get
   it. Use 018's shared helper in kyubi-source-process (rules.md 11); a crate named for SQL
   sinks should hold nothing a CSV reader needs.
3. CSV in fails its own smoke case: `native-csv-in` ends "deadline elapsed" at both depths.
4. Same as batch 1 fix 2: `native-sql-in-postgres` needs a hand-set variable
   (`env:KYUBI_SQL_IN_USER`), a third name beside the batch 1 ones. Cases must run unaided.
Not run: the SQL in real-server cases (they depend on 1 and 4; the SQL Server one also on batch
1 fix 1). Batch 2 cannot merge before batch 1.

### Batch 3 — reviewed 2026-11-13 on the laptop: REDO, not merged (branch at 8bc7a90)
Passed here: fmt; clippy on the six crates; 19 tests (wire probes and unit tests); loopback
smoke at both depths for Mitsubishi MC, MTConnect, BACnet and DNP3. Every file is inside the
lane's folders.
Fixes before merge:
1. The shared source contract fails for all five in `cargo test`:
   `installed_shared_source_contract` panics at crates/kyubi-plant-source/src/qualification.rs:84
   (no "READY" line). Likely cause, the same in batch 2: the harness calls `canonicalize()` on the
   repository root, which on Windows gives a `\?\` path, and then joins it with forward
   slashes for the simulator script; that path is not valid there.
2. This is the third copy of an install-and-qualify harness in this lane (kyubi-sql-sink,
   kyubi-plant-source) beside 018's shared helper. One helper, the existing one in
   kyubi-source-process (rules.md 11). Fix it once for batches 2 and 3.
3. SNMP fails the smoke run's shared contract at both depths: "Reference package could not be
   resolved", after first needing a hand-set `KYUBI_SNMP_COMMUNITY`. Cases must run unaided
   (batch 1 fix 2) and this one must PASS.
Not run: the real snmpd and MTConnect agent cases in Docker (after the fixes). Not checked
yet: how much of each protocol is implemented against what the README claims; none of the
five has met real equipment.

## Batch 4 — pushed in over HTTP (owner 2026-11-13)
Status: BRIEF
Branch: `adapters/telegraf-in`, made from origin/main (needs nothing from batches 1-3). Lane
rules as before; both are copies of `template-source` and pass the shared source suite unchanged.

| # | Adapter | Folder name | Proof available |
|---|---|---|---|
| 1 | Telegraf in (Influx line protocol over HTTP) | `native-telegraf-in` | a real Telegraf, exact tag, in Docker on the laptop |
| 2 | HTTP push in (JSON posted to Kyubi) | `native-http-in` | loopback only |

1. Telegraf (from an OT engineer: plants already run it to collect from devices). Kyubi
   listens and accepts what Telegraf's own outputs send: line protocol on the `/write` and
   `/api/v2/write` paths, gzip or plain, token by `env:` reference. Confirm the format and the
   paths from the public Telegraf / InfluxDB documentation and cite them. Measurement, tags,
   field and timestamp become the point's name and the reading; nothing is dropped, an
   unparseable line is refused with its cause and the rest of the batch kept. Answer success
   only for what the host has taken (see "Sources that consume" in tasks/lanes/README.md: a
   sender that retries may repeat, never skip). Tutorial: point an existing Telegraf at Kyubi
   by changing one output block; and the other direction with no adapter (Telegraf reading
   the MQTT that Kyubi sends).
2. HTTP push in: the same listener idea for systems that can only post JSON. Field names by
   setup data (name, value, time, quality by JSON pointer); bounded body; token by reference.
One shared listener crate for both, no copies. Smoke cases need no hand-set variables.

## Batch 4 Result
1.
2.
Could not run here:

## Batch 5 — open-source databases out, as profiles (owner 2026-11-13: open source first, generic first)
Status: BRIEF
Branch: `adapters/open-databases-out`, made from `adapters/databases-out` (it needs that
branch's shared SQL sink and readable rows). Rule 13 is the point of this batch: each of these
is a profile, a `connectors/<name>` folder of data over the existing generic sink, with no
new crate. If one cannot be said as data, add the missing choice to the generic sink once and
say what it was in Result; do not fork it.

| # | Destination | Folder name | Proof available |
|---|---|---|---|
| 1 | TimescaleDB (PostgreSQL profile; readable rows in a hypertable) | `native-timescaledb` | official image, exact tag |
| 2 | MariaDB (MySQL profile) | `native-mariadb` | official image, exact tag |
| 3 | QuestDB (PostgreSQL wire profile) | `native-questdb` | official image, exact tag |
| 4 | ClickHouse (HTTP interface) | `native-clickhouse` | official image, exact tag |

Each keeps the sealed evidence and the readable rows exactly as batch 1 does, each row pointing
back at its evidence; the same record twice gives one row (say how each engine guarantees it,
and if one cannot, say so plainly and mark that destination "may repeat"). Confirm each
engine's dialect points from its public documentation and cite them in the profile. Check
each licence allows our use as a destination we connect to (we ship no part of it) and note
it in the README. Tutorial per destination ends with one plain query for one point over a time
range returning rows. Smoke cases need no hand-set variables.

Layout as data (owner 2026-11-13: "we are getting tightly coupled with column names; it
should be generic"). Today the readable row's columns are one fixed list in the shared sink
(`COLUMNS` in crates/kyubi-sql-sink/src/readable.rs: source_time_ms, value_i64 ...); only the
table name is setup data. Change it in this batch, once, in the generic sink, for the five
merged databases and the four new ones:
- A layout is a data file: table name, and for each column its name, which neutral field
  feeds it (source time, observed time, device, point, value, quality, evidence log and
  position ...), its type and its time unit. The shipped layout reproduces today's columns
  exactly, so nothing already written changes.
- A site may select its own layout (its own column names, fewer columns, one value column
  typed per point, a time column as a timestamp) with no code change. A layout that drops
  the evidence reference, names a column twice or asks for a field that does not exist is
  refused with its cause. No column name in Rust outside tests.
- The same layout file drives the webhook's JSON field names and InfluxDB's field and tag
  names. Test: the same records through the shipped layout and through a renamed one return
  the same values to the tutorial query written with each layout's names.

## Batch 5 Result
1.
2.
3.
4.
Could not run here:

### Review fixes — Batch 1 (2026-11-13)
1. Removed incompatible sqlcmd `-h -1` from probe, initialize and observe; retained `-y 0` for untruncated evidence. Observer ignores non-data header rows. Real SQL Server still cannot run here: pinned image pull fails with `Forbidden`; laptop re-run remains required.
2. Smoke cases now declare their fixture credentials in case-owned `environment` data, separately for loopback and real servers. The existing smoke runner passes that same environment to installation, collector and shared qualification. No real secrets or hand exports are required.
3. Replaced the five tutorials with adapter-specific Windows PowerShell commands, permissions, query examples, expected values and failure behavior.
4. Added default declared `readable-evidence-v2` alongside the original evidence shapes. SQL companion tables commit atomically with evidence and use the same log/position primary key. Separate signed, exact unsigned, floating, boolean and text columns retain type; timestamps and quality stay nullable when absent. InfluxDB writes a readable measurement and evidence at source time (observation time only when no device clock exists); webhook includes the same readable JSON plus its evidence identity. No asset, semantic kind, measure, unit or sort is invented: those context fields are absent from delivered raw records. Generic record kind is retained.
Validation: real PostgreSQL 16.4, MySQL 8.4.3 and InfluxDB 2.7.11 query probes return temperature values 21/22/23 over the declared time range, after duplicate delivery, with exactly three evidence and three readable rows. The webhook loopback query returns the same three typed values once each. New deterministic fixture and query checks are reusable scripts beside the shared tests. Scoped fmt/clippy and 27 tests pass; all five enabled installed sink contract tests still fail only at the unchanged overlay WAL guard. Full host smoke still requires supported WAL storage; Windows execution and real SQL Server confirmation remain for the reviewer. No production engine edits.

### Batch 1 — re-checked 2026-11-13 on the laptop: PASS, merged into main (branch at 8683490)
Run here: fmt; clippy on the six crates; 32 tests; smoke at both depths for all nine cases with
no hand-set variable: PostgreSQL, MySQL, SQL Server, InfluxDB and webhook against their
stand-ins, and real postgres 16.4, mysql 8.4.3, SQL Server 2022-CU16 and influxdb 2.7.11 in
Docker. Each tutorial's query step followed: one point over a time range returns 21, 22, 23
once each from every database and from the webhook's JSON, also after the same records are
delivered twice. No file outside the lane's folders except tools/smoke/run.py (one parameter
passed on) and Cargo.lock; no engine edits. Containers 4 -> 4, volumes 3 -> 3.
Fixed by the reviewer on the branch (two lines): the runner did not hand a case's credentials
to the step that starts the collector; the SQL Server case named its user variable differently
from the adapter.
Carried: (1) the records an adapter receives carry no asset, kind, measure, unit or sort, so the
readable rows have none; that is WANT 2a3a4a. (2) Each database is still a small crate of its
own (100-150 lines of dialect) over the shared sink, built before rules.md 13; batch 5 turns
dialects into profiles and these five should follow. (3) One run of the SQL Server stand-in
case timed out because the feeding `template-source` refused with "Budget" under load; it
passed three times after. That is the main lane's template, not this adapter; watch for it.

### Coupling audit, 2026-11-13 (owner: "check what is implemented for tight coupling"; rules.md 13)
Read from the branches, top items verified by the reviewer. These block a merge where marked.
SQL / REST / CSV in (`adapters/sql-rest-csv-in`): NOT merged until 1-4 are done.
1. SQL in reads a table that must have columns named `id`, `value`, `source_time_ms`
   (the SELECT is fixed in each driver's `poll`). A customer's table never looks like that.
   Table, key column, value column(s), time column and their types are setup data; the query
   is built from them; no column name in Rust.
2. SQL in refuses any table whose keys are not 1, 2, 3 ... without a gap. Real tables have
   gaps. Make "strictly increasing" the rule; "no gaps" a stated policy choice.
3. The engine is chosen by a `match` on "postgres" / "mysql" / "sqlserver" in native-sql-in:
   a new engine needs code. An engine is a profile over the generic SQL piece (the same
   profiles batch 5 introduces for writing).
4. `native-rest-in` is a second REST / JSON reader beside the profile-driven one on
   `adapters/business-systems-in`. One generic HTTP JSON reader; this becomes a profile of it
   (agree the shared crate's name in your Result; the other lane is told the same).
5. CSV in: extension, delimiter, header row and time format are setup data, not `.csv`, comma,
   header, Unix milliseconds only.
6. `kyubi-poll-source` decides what a credential is from the field's name ("username",
   "token"): declare the purpose in setup.toml.
Databases out (merged; fix in batch 5 with the layout work): the `{table}_readings` name, the
InfluxDB measurement names and the webhook's JSON keys are part of the layout file too.
Plant protocols in (`adapters/plant-protocols-in`), smaller, before merge: the tables of
Mitsubishi device codes (only D and M today), DNP3 kinds, BACnet object types and the SNMP
version are data files, so a new device family is a line of data.
Telegraf in: fine as it is.
Across branches (do not fix alone; say in Result what you would share): three shared source
crates repeat one lifecycle (`kyubi-plant-source`, `kyubi-poll-source`, `kyubi-push-source`).


### Coupling audit result — SQL / REST / CSV in
Branch: `adapters/sql-rest-csv-in`. FIXED items 1-6, no engine edits.
1. SELECT projections now come from validated setup data: table, positive integer key
   column/type, one or more value columns/types, optional clock column/format and reviewed
   query/conversion templates. Drivers expose nullable text cells, not source column names.
   Types: JSON (exact source text), text, signed/unsigned integers, finite float and boolean.
   Multiple values retain their configured source names. SQL Server float style 3 is profile
   data. Renamed multi-column, bad-identifier/type and replay tests pass.
2. Strictly increasing is the default. Starting at 5 and jumping to 42 succeeds; duplicate
   or backwards keys fail before any offer. `contiguous` explicitly selects the old no-gap
   policy. Cursor storage still advances only on the following Read: may repeat after a
   crash, never skips. Existing durable cursors accept positive u64 positions; text/UUID
   source keys are refused, not hashed or silently truncated. Opaque cursor support would
   be a coordinated adapter-cursor extension, not an engine patch in this lane.
3. Removed the engine-name match and the source's MySQL/SQL Server driver dependencies.
   Existing wire executables serve the same generic SQL source through an injected driver.
   `profiles/*.toml` chooses artifact/mode, unique package id, qualified versions, public
   references and setup/query defaults. Bounded original profile text is captured in the
   reviewed manifest entry arguments; runtime Describe/version admission uses it. A new
   compatible engine/version is data, no Rust registry. Default PostgreSQL composition is
   retained for compatibility; genuinely new wire protocols still require a driver port.
   The profile test changes id/version as data and proves later original-file edits do not
   change the running descriptor.
4. Shared crate name for both lanes: `kyubi-http-json-reader`. The existing record planner,
   decoder, login/header handling and simulator were extracted from `native-http-json` on
   `adapters/business-systems-in` at 5fca2ac; the signal capability shares that transport and
   authorization. `native-rest-in` is now a data profile, with only an old-name compatibility
   facade. Its smoke builds/runs the generic `native-http-json` executable. The business lane
   should retain its collection CLI and use `pub use kyubi_http_json_reader::*`; this older
   branch does not transplant newer engine helpers. Adapter-side limit deserialization
   bridges its existing engine APIs. Profile metadata, credentials, headers and citations
   are data; packaging captures and hashes profile bytes beside the executable. Initial
   package review/install and profile-tamper tests pass. Existing polling tests moved with
   the implementation, without dropping their assertions.
5. CSV extension, ASCII delimiter, header record (zero = headerless), headerless column names,
   clock column and clock format are setup data. Tests cover semicolon .dat, RFC3339,
   preamble/header record 2, explicit naive UTC formats, exact physical multiline identity,
   invalid rows and crash replay. Times do not overflow or truncate submillisecond precision.
6. `credential_purposes` is explicit setup metadata. Unrelated account_ref/secret_ref fields
   prove roles do not come from names. SQL normalizes declared roles only at the existing
   driver authentication port. No inline credentials or remote acknowledgements were added.

Validation: build-setup fmt and scoped all-targets clippy -D warnings pass. Scoped tests:
51 passed, 8 failed, 0 ignored; final focused schema, metadata, inventory and polling checks
also pass. Native PostgreSQL, MySQL, SQL Server, CSV and generic HTTP source probes pass;
real PostgreSQL 16.4 and MySQL 8.4.3 read/restart probes pass with exact row identity/time.
The small adapter-side probe entry wrapper applies each case's environment to metadata too,
then calls the unchanged existing source probe; it is not another installer or contract suite.

Could not complete here: five source WAL contracts (CSV, generic HTTP JSON, default SQL,
MySQL-source and SQL Server-source) and three existing sink WAL contracts (PostgreSQL,
MySQL, SQL Server) fail only at UnsafeStorage on overlay, before their durable scenarios.
All remain enabled; no storage bypass or engine edits. Full host smoke and Windows execution
remain for supported reviewer storage. SQL Server's pinned real image pull was already
Forbidden; no real SQL Server pass is claimed. The source contract still has no sealed-through
acknowledgement; the agreed next-Read handoff and crash-repeat wording remain.

Across branches: do not consolidate the three source lifecycles here. A joint follow-up could
share Describe/Validate/Open/Read/Stop dispatch, reply admission, pending/drain handling and
credential metadata behind poll/event/push ports, keeping wire logic and consuming-source
cursor/ack policy outside that common lifecycle. Plant and push lifecycles were not changed.
## Laptop re-check 2026-11-13 evening, `adapters/telegraf-in` a400d9d merged onto main 03eedab: NOT merged
Passes: no engine edits; format, lint, the three crates' tests and the guard (after fix 2 below).
Fails: every smoke case (`native-telegraf-in`, `native-telegraf-in-server`, `native-http-in`,
short and deep) ends "deadline elapsed". Each one starts, seals values, then the shared outage
step stops the sender and waits for a gap that never comes: a listener cannot see that its
sender died. The smoke run was never run in the cloud, so this is its first run.
Fix on the branch, then say so in Batch 4 Result (I re-check when the branch moves):
1. Silence is loss, as data. The shared listener (`kyubi-push-source`) reports loss to the host
   once when a source that has delivered goes quiet for longer than an expected interval, and
   the host does the rest (one gap per point, "still down", "recovered" on the next delivery).
   The interval is a setup field with a default from policy.toml, not a number in Rust; a
   sender that only posts on change can switch it off, and then says so in `status`. Smoke
   cases set it short. No change to the smoke runner or the shared suite.
2. Main changed under you (task 022): package files are read at run time. In
   `kyubi-push-source` `Documents`, read policy, setup, versions and rating through
   `kyubi_source_process::data::toml("<file>.toml", <compiled default>)` as
   `crates/template-source` now does, instead of `toml::from_str`. Merge origin/main first
   (two conflicts: Cargo.lock, take main's and let cargo update it; this file, keep both).
3. Tutorial: add what a person sees when the sender goes quiet.

### Retained Batch 2 build and review record
1. SQL polling: source-v4, one immutable event row per JSON reading, actual server release admission, source timestamps, SELECT-only polling via added read methods on the existing Batch 1 drivers (no driver copies). Atomic local positions/file lease and next-Read handoff live in the existing shared crate. Immutable contiguous keys from 1 are required; a missing key fails instead of being skipped. Three reused wire simulators, three pinned real-server cases, README and tutorial. All three process replay probes PASS; real PostgreSQL 16.4 and MySQL 8.4.3 PASS with SELECT-only source_reader accounts. Contract gap (lane rule 4): no "sealed through" acknowledgement; approved interim semantics are "may repeat after a crash, never skips", committing only on the following Read and retaining stable table/key bytes.
2. REST polling: source-v4, bounded GET-only transport and strict JSON projection reused from the existing implementation; no new HTTP client/parser. Declared root/array/escaped pointers, bounded snapshot pages, source Unix-millisecond timestamps, optional bearer references, verified TLS, explicit numeric-loopback HTTP fixture only, no redirects/retries. Every failed poll is explicit; pending oversized values are not dropped. Loopback, smoke, README and tutorial PASS, including HTTP failure, malformed/ambiguous JSON, missing paths and reply-budget tests. Peer application release remains unannounced.
3. CSV polling: source-v3, immutable UTF-8 header CSV folder, full-file hash and physical record start line identity, multiline/CRLF support, exact field strings and optional original timestamp. Does not write, delete, rename or mark an input; reuses the shared cursor/handoff instead of copying it. Folder simulator, smoke, README and tutorial PASS. Tests cover crashes, next-Read advancement, changed versions, malformed headers/time and lost inbox. Contract gap (lane rule 4): no "sealed through" acknowledgement; approved interim semantics are "may repeat after a crash, never skips", committing only on the following Read. Producer retains immutable published inputs.
Validation: preflight, cargo fmt --check, scoped all-targets Clippy -D warnings PASS. Full scoped attempt: 35 PASS, six WAL failures; added root-pointer coverage and final targeted run: 36 PASS with those six already diagnosed checks explicitly filtered. All five walkthrough cases PASS. Real PostgreSQL/MySQL replay probes PASS without remote writes by the adapters. New dependency licences audited: permissive MIT/Apache/BSD, no GPL family. Engine unchanged. Three adapter commits on the stacked Batch 2 branch.
Could not run here:
- The unchanged shared source exercise for native-sql-in, native-rest-in and native-csv-in fails when opening its reference WAL in the reference WAL: UnsafeStorage, filesystem overlay. It remains enabled. All three unchanged Batch 1 SQL sink shared-contract regressions fail at the same WAL guard in kyubi-sink-process/src/conformance.rs; they also remain enabled.
- REST short/deep ordinary CLI smoke builds successfully, but fails while sealing mapping-history on overlay. Other full CLI smoke cases are not claimed. All declarations and exact image pins validate; complete WAL/outage/rate/replica checks remain for trusted local storage.
- SQL Server real-container validation remains unavailable: its pinned Batch 1 image pull was denied with Forbidden and the image is not installed. TDS loopback replay is verified. No TLS or storage guard was weakened.
- GitHub API was Forbidden during Batch 1. The Batch 2 branch push and stacked PR attempt are reported in chat; no main push or merge.


### Retained Batch 2 review fixes (2026-11-13)
1. Removed the custom qualification path. All three installed source tests call `kyubi_source_process::conformance::qualify_smoke`, which starts the declared peer using ordinary repository paths (no Windows verbatim-path/forward-slash mixture), then uses 018's `install_native` and `qualify_cases`. It checks installed resolution/open/Browse, including explicit fixture credentials, before opening the reference WAL. Linux now reaches only the unchanged overlay guard for all three. Windows execution remains required; it cannot be performed in this Linux environment.
2. Deleted kyubi-sql-sink/src/source_qualification.rs. CSV and REST have no SQL crate dependency. Neutral next-Read cursor/lifecycle code moved once to the named kyubi-poll-source crate; SQL-specific row ports and all three existing drivers remain where they were. The source probe moved to kyubi-source-process tests. No alternate factory or WAL exercise remains.
3. CSV smoke's readiness regex was double escaped: it truncated folder names at backslashes or the letters r/n. Corrected all Batch 2 readiness expressions; the independent native probes now assert full endpoint capture. Literal Windows and Linux paths containing spaces, r/n and backslashes validate. CSV replay/source-time checks pass. Full short/deep host smoke still requires supported WAL storage and is not claimed here.
4. SQL cases declare their own username/password fixture values, including the distinct SQL Server password. The shared smoke runner and qualification helper use only those explicit case values; no hand exports. SQL Server source fixture commands also drop the incompatible sqlcmd -h/-y combination.
Validation: scoped fmt and all-target clippy pass. PostgreSQL and MySQL real source probes pass with read-only source_reader accounts and byte-identical crash replay; SQL Server remains blocked by the pinned image pull's Forbidden response. The three installed source checks resolve/open/Browse successfully, then are refused by the unchanged overlay WAL guard. All original sink regression checks remain enabled; their WAL limitation is unchanged. 47 scoped non-WAL adapter/support tests pass. Source-process lib checks: six pass; the unchanged thousand-channel outage test is refused by the same overlay guard (outage.rs:161). Session checks are reported separately below. Inherited Batch 1 fixes were cherry-picked onto this branch without a merge. No production engine edits; shared source-process changes are qualification/test tooling only.

Source-process session validation: 25 pass; shared_qualification_requires_a_real_process_outage_and_sealed_recovery is blocked at the unchanged overlay WAL guard (tests/session.rs:1228). No production process code changed.

### Batch 2 Result — caught up (2026-11-13 evening)
Merged origin/main 6de865c into adapters/sql-rest-csv-in; BUILT, caught up. Kept both lane texts and retained the old Batch 2 build/review results here; deleted the retired codex-cloud lane file. Shared polling documents and HTTP-reader documents now use the standard pinned runtime data API for setup, policy, versions, rating and profiles. SQL runtime treats the captured --profile-data argument as the compiled default; HTTP inventories/maps profile.toml and reads it through host-pinned data, never from an executable-relative path. Explicit --profile filesystem inputs are restricted to metadata/package assembly using the existing bounded reader. Record-reader JSON profiles are logical reviewed document keys, with no separate filesystem loader. Removed the old remote-deserialize limits bridge because main now provides Deserialize on those shared limit types. Next-Read positions, stable identities and the no-sealed-through contract gap remain unchanged: may repeat after a crash, never skips. No new engine edits.
Checks: architecture guard, format and scoped all-target clippy -D warnings PASS. Scoped suite: 52 passed, 8 failed, 0 ignored; every failure is the unchanged overlay UnsafeStorage guard (five source qualifications and three original sink qualifications). The extended actual installed HTTP-profile test additionally PASS: package review/install supplies the data envelope, Describe sees the selected profile identity, and editing the installed profile makes startup fail closed. All three explicit SQL engine profile metadata commands PASS without a mode environment. Real PostgreSQL/MySQL SELECT-only crash/replay probes PASS. SQL Server's previously Forbidden pinned image and Windows execution remain unavailable.
Main's tools/smoke/run.py is retained byte-for-byte. The old change was needed to pass declared fixture credentials to metadata/preflight as well as collection/qualification; main handles host credential environment, and SQL MySQL/SQL Server case metadata commands now select --poll-source plus their profile explicitly instead of depending on a mode environment. Normal MySQL source short/deep host smoke stops at the mapping-history overlay guard before collection; no durable host-smoke PASS is claimed. Tutorials and READMEs explain reviewed runtime replacements and assembly-only profile inputs.
