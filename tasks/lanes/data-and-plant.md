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
Status: WAITING (starts when batch 1 is BUILT; branch `adapters/sql-rest-csv-in`)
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
Status: BUILT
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
1. SNMP — BUILT: clean-room v2c GET/GETNEXT, bounded subtree Browse and native types; correlated replies and explicit poll errors. v3/authPriv is not implemented. Loopback plus pinned snmpd native-process probes pass; README/tutorial and two smoke cases included.
2. MTConnect — BUILT: probe/current/sample for XML schema 2.0/2.2, discovered DataItem points, original timestamps/attributes and explicit instance/sequence loss. Loopback plus pinned official agent native-process probes pass; README/tutorial and two smoke cases included. Structured DataSets/Tables and assets are not implemented.
3. BACnet/IP — BUILT: unicast Who-Is/I-Am, unsegmented ReadProperty/ReadPropertyMultiple, Object_List Browse, native primitive bytes/status flags. Loopback process probe passes. COV, routing/BBMD, segmentation and writes are not implemented. No verified permissive external simulator image selected; loopback-only smoke, README/tutorial included.
4. DNP3 — BUILT: checked TCP link CRC/transport framing, class-0 integrity and class-1/2/3 event reads, native flags/time, overflow loss and catalog Browse. Loopback process probe verifies receipt confirmation only on the following Read after a batch drains; no alarm acknowledgement/control. Stable event payloads may repeat after a crash, never skips under the retaining-peer/next-Read policy. Contract gap (rule 4): the source contract has no "sealed through" acknowledgement, so next-Read receipt confirmation cannot guarantee durable consumption/exactly-once. No engine changes. Relative-time objects and application fragmentation fail explicitly. No verified permissive external simulator image selected; loopback-only smoke, README/tutorial included.
5. Mitsubishi MC — BUILT: clean-room SLMP 3E binary TCP 0401 D-word/M-bit reads, validated route/length/end code and declared-point Browse. Loopback process probe passes; no fabricated time/quality, writes or control. Loopback-only smoke, README/tutorial included.
Checks: scoped format check and all-target clippy with -D warnings pass. Nineteen tests pass (fourteen codec checks and five independent native-process probes), including bad replies, sequence/overflow loss and deferred DNP3 receipts. Both digest-pinned real-server native probes pass separately. Python syntax and seven smoke/image declarations validate. Shared lifecycle/budgets/transport live once in kyubi-plant-source; installed qualification uses the existing kyubi-source-process helper; codecs remain in their packages.
Could not run here: all five `installed_shared_source_contract` tests reach the unchanged reference WAL and fail at `Open(UnsafeStorage { filesystem: "overlay", ... })` before qualification can execute. They remain enabled. Full installed host smoke paths likewise require WAL-approved storage and were not run; the two real-server checks above exercise the native exchange, not durable host smoke. No check or storage guard was weakened.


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
Status: BUILT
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
Shared listener: `crates/kyubi-push-source`; protocol parsing stays in each concrete package.

## Batch 4 Result
1. Telegraf in — BUILT: native-telegraf-in accepts plain/gzip Influx line protocol on /write and /api/v2/write. The full measurement/sorted tags/field form each configured point; typed values, complete source nanoseconds, precision, routing labels and original line remain in readings. Numbered causes refuse bad lines/fields while valid siblings remain queued; unselected points are explicitly refused. Token references use source-v4 private credentials. Loopback smoke plus pinned telegraf:1.32.3-alpine real outputs.influxdb_v2 gzip case; its byte-transparent owned bridge reaches a loopback-only listener without host networking. Real Telegraf native probe PASS. README cites public Influx/Telegraf docs; tutorial shows one output block and direct Telegraf MQTT consumption of existing Kyubi output. Contract gap (rule 4): no "sealed through" acknowledgement. HTTP success follows the next valid host Read after the entire offered request, never mere queueing or Close/EOF; may repeat after a crash, never skips under the agreed retaining-sender/next-Read policy. No claim of durable sealing or exactly-once delivery.
2. HTTP push in — BUILT: native-http-in accepts JSON objects/arrays on /push, with setup-owned name/value/time/quality JSON pointers and declared point names. Original records/unknown fields, exact large numbers, source clock/quality and stable retry identity are retained. Plain/gzip admission, token references, fixed numbered partial refusals and bounded pending handoff are shared once in kyubi-push-source; parser logic stays in each package. Loopback smoke and native HTTP/authentication/replay/drain probe PASS. README/tutorial included. Contract gap (rule 4): source-v4 has no "sealed through" acknowledgement; success uses the next-Read interim policy. May repeat after a crash, never skips when the sender retains/retries unconfirmed input; Close/EOF never confirms it. No engine edits.
Validation: scoped preflight fmt --check and all-target clippy -D warnings PASS. Ten tests PASS (eight format/mapping checks plus two actual native-process HTTP probes). Probes cover authentication, both write paths, gzip/plain limits, malformed siblings, Close and invalid-Read fail-closed behavior, exact crash replay, and StopIntake drain. Both installed package preflights resolve/open/Browse successfully through the existing installed factory. Existing install_native/qualify_cases exercise is reused unchanged; no alternative factory, WAL exercise or storage override. Python syntax and all three smoke/image declarations validate. One commit per adapter; branch created directly from origin/main at 59a29d3. No merge, registration edits or production engine changes.
Could not run here:
- Both enabled installed_shared_source_contract tests fail at the unchanged reference WAL guard in kyubi-source-process/src/conformance/installed.rs:91, Open(UnsafeStorage { filesystem: "overlay", ... }), after their positive installed preflight. Their durable rate/outage/reopen qualification cannot execute here; tests remain enabled.
- native-http-in normal CLI smoke at short and deep paths fails at the same overlay guard while opening mapping-history, before collection. Full Telegraf CLI smoke (including the real agent case) was not repeated on this unsupported storage; the separate real native Telegraf probe above passes and is not claimed as durable host smoke.
- Windows/laptop execution still needs the reviewer. No guard was weakened and no PASS is claimed for blocked WAL tests.

## Batch 5 — open-source databases out, as profiles (owner 2026-11-13: open source first, generic first)
Status: BUILT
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
1. TimescaleDB: BUILT as data over native-postgres, pinned 2.17.2-pg16. Real readable
   hypertable metadata checked. Transactional evidence + readable writes, exact evidence
   comparison and partition-inclusive uniqueness make an identical replay one row. Both
   shipped and renamed layout queries return 21/22/23 once each after reconnect/replay.
   Loopback and real pinned-server probes pass; tutorial, licence/dialect sources and
   unaided loopback/Docker smoke declarations included.
2. MariaDB: BUILT as data over native-mysql, pinned 11.4.4. Explicit InnoDB tables,
   transactional duplicate-key no-op and exact evidence comparison. Both layouts pass
   loopback and real pinned-server replay/point-time queries. No MariaDB/GPL code or server
   is shipped: the existing permissive network driver is reused. Tutorial and fixtures
   supply their own public credentials.
3. QuestDB: BUILT as data over native-postgres, pinned 8.2.2; **may repeat**. Separate WAL
   inserts cannot atomically commit the evidence/readable pair. No host prefix advances
   until statements and exact readback complete; replay repairs partial pairs. WAL dedup
   eventually leaves one logical key. Sync server commit mode and one writer per key are
   required; there is no atomic compare-and-insert for concurrent conflicting evidence.
   Nullable full-range integers/clocks/booleans use exact text when native types cannot
   represent them. Timestamp overflow/range errors refuse confirmation. Shipped and
   renamed native-timestamp layout queries both pass against the pinned engine and the
   loopback peer. README/tutorial/smoke explicitly mark may-repeat and explain limits.
4. ClickHouse: BUILT as data over native-webhook's generic SQL/HTTP choice, pinned
   24.8.4.13-alpine; **may repeat** physically. A complete wide evidence/readable row and
   FINAL view expose one logical key; ReplacingMergeTree is not physical uniqueness.
   Stable dedup token, exact pre/post readback, synchronous inserts, fsync settings and
   complete bounded HTTP response checks precede confirmation. One writer per key is
   required to exclude conflicting concurrent writes. Both layouts pass loopback and
   real pinned-server replay/point-time queries. README, licences, public dialect sources,
   tutorial and unaided smoke declarations included.

Layout as data: BUILT for all five original sinks and all four profiles. The shipped
crates/kyubi-sql-sink/layouts/default.toml reproduces the existing column names, SQL type
choices, JSON scopes and Influx aliases. A bounded absolute TOML file selected in the
layout setup field changes table/column names, field selections, types and time units;
there is no COLUMNS constant or output-column literal in production Rust. Neutral field
extraction stays in Rust; SQL DDL/type maps/write statements are data, including for the
three original SQL drivers. The same selected file drives webhook JSON scopes/names and
Influx measurement/field/tag names. No existing table is migrated or rewritten. Changing
the wide HTTP SQL schema requires a fresh evidence table as documented.

The renamed example uses fewer columns, journal/ordinal references, event, sensor, a
native at_utc timestamp and one signed reading column. Site point selectors and typed value
selection require no code. Missing/conditional/duplicate evidence references, duplicate
names, unavailable fields, unsafe identifiers, incompatible scalar types, overflowing or
truncated time conversions, and unrepresentable Influx gap layouts are refused with their
cause. A non-reading record still has evidence and an Influx event field. No missing source
clock or semantic context is invented. Each tutorial includes both selected-layout query
checks; renamed-query.toml supplies corresponding independent real-server observations.

Generic choices added once to the existing sink: captured/inventoried profile files and
bundle-relative arguments; data-defined version extraction, schemas, transactions,
readback waits, physical partition/sequence bindings, type maps and lossless text choices;
SQL-over-HTTP/JSON-lines with complete response checks. All profile SQL/dialect facts were
checked on pinned servers and against official public documentation sources on GitHub.
Chrono (already in the lockfile, MIT/Apache) handles checked UTC timestamp formatting.
No new crate, vendor registry, copied codec/installer or engine edit.

Validation: build-setup fmt --check and scoped all-targets clippy -D warnings pass for
kyubi-sql-sink and all five existing sink crates. The scoped cargo test --no-fail-fast run
finished 43 passed, 8 failed, 0 ignored; final shared unit checks including the added gap and
integer/float safeguards pass 18/18, and the HTTP 200-with-error-body regression passes.
All nine destinations pass loopback replay with both layouts. Webhook point/time JSON
queries return 21/22/23 with both sets of names. Real PostgreSQL 16.4, MySQL 8.4.3, InfluxDB
2.7.11 and all four new pinned engines pass exact evidence/replay/count and point/time
queries with both layouts. Fixture readiness now waits for final TCP SQL servers and the
final influxd process, avoiding temporary initialization servers. Fixtures require no
hand-set credential variables and remove only their owned labelled containers/volumes.

Could not complete here (guards and engine unchanged):
- installed_sink_shared_contract for native-postgres, native-mysql, native-sqlserver,
  native-influxdb and native-webhook: UnsafeStorage at the unchanged local WAL open on
  overlay. All four profile host smokes at both depths previously stopped at mapping-history
  on overlay; the final TimescaleDB host smoke repeats that storage gate. Native protocol
  and real readable-query probes run independently of the host WAL; they are not claimed
  as full host smoke passes. Real-server host smoke cannot pass that same storage gate.
- data_profiles_contract for native-postgres (both profiles), native-mysql and native-webhook:
  kyubi-config/src/packages/qualification.rs rejects_dropped_shape copies only the executable
  into its synthetic upgrade but retains the inventoried profile.toml. It fails NotFound
  before its dropped-shape check/WAL scenario. Lane rule 4 gap: that existing engine-side
  upgrade helper must copy every inventoried file. The suite remains called unchanged;
  no bypass, second installer or engine patch was introduced. Actual initial review/install
  and installed profile runtime pass in replay/blocked checks.
- Both real SQL Server layout probes: pinned 2022-CU16-ubuntu-22.04 image configuration/layer
  pull returns Forbidden. SQL Server passes both loopback layouts and replay checks; real
  declarations/queries remain for the laptop. Windows/PowerShell execution is unavailable.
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


### Coupling audit result — plant protocols in
Branch: `adapters/plant-protocols-in`. FIXED the four requested fact tables; no engine edits.
1. Mitsubishi MC: `connectors/native-melsec-mc/devices.toml` supplies device prefix, wire
   code, bit/word mode, radix and maximum address with its public reference. Request and
   channel encoding use that table. Shipped D/M frames remain identical. An extension test
   adds the hexadecimal X bit-device row as data and checks its exact read frame; invalid
   radix/range facts fail. The read command remains fixed; data cannot add a write.
2. DNP3: `connectors/native-dnp3/objects.toml` supplies every supported group/variation,
   emitted point kind, length, primitive coding and timestamp presence. Point validation
   and decoding share that table; no binary/analog/counter name registry or group/variation
   size table remains in Rust. The shipped 21 rows reproduce previous bytes, flags, values
   and times. The extension test decodes a flagged 16-bit frozen-counter row through an
   existing primitive without code registration. Duplicate tuples and impossible widths
   fail. New wire primitives/qualifiers remain explicit capabilities, not invented support.
3. BACnet: `connectors/native-bacnet/objects.toml` supplies object-type names/codes used by
   discovery. The original selected types remain; named and numeric addresses map to the
   same object. Tests add a proprietary type as a row and reject duplicate/out-of-range
   codes. Explicit numeric admission and primitive ReadProperty/RPM behavior remain;
   Browse keeps native numeric identities, so existing output does not change.
4. SNMP: `connectors/native-snmp/protocol.toml` supplies community security format, version
   name and BER integer with its public source. Request encoding, reply validation and
   advertised evidence all use those facts; only the shipped v2c profile is qualified.
   A test varies the integer through data; USM/v3 is still refused rather than relabelled
   as community support. GET/GETNEXT remain the only request operations.

Each README/tutorial points to its fact file and provides the exact extension-test command.
Facts remain adapter-owned; no protocol vocabulary was added to shared lifecycle code, no
vendor SDK/GPL code was introduced, no new crate/dependency was needed, and no extra source
installer or contract suite was created. Compatible families are data rows; a genuinely new
wire shape still needs one generic protocol capability before it can be declared.

Validation: build-setup fmt --check and scoped all-targets clippy -D warnings pass. Scoped
four-adapter tests: 19 passed, 4 failed, 0 ignored. Final data-extension unit checks and all
four native wire probes also pass. The four enabled installed_shared_source_contract tests
fail only at the unchanged kyubi-source-process conformance WAL open: UnsafeStorage on
an overlay filesystem. No storage guard was weakened. Full host/durable smoke, Windows and
real equipment are not claimed. Existing protocol limitations and DNP3's sealed-through
acknowledgement gap remain documented; no confirmation/cursor semantics were changed.

Across branches: leave kyubi-plant-source, kyubi-poll-source and kyubi-push-source lifecycle
consolidation to the coordinated follow-up. Share neutral source dispatch, admission and
pending/drain mechanics behind poll/event/push ports, with protocol logic and consuming
ack/cursor policy injected. The source-lane audit chose `kyubi-http-json-reader` as the
shared HTTP JSON implementation name for the business lane; this plant branch does not
copy or change that code.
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

### Batch 4 Result — caught up (2026-11-13 evening)
Merged origin/main 6de865c into adapters/telegraf-in; kept both lane texts and main's smoke runner. BUILT, caught up. Shared Documents now uses the standard pinned runtime TOML API for setup, policy, versions and rating. The shared listener reports Silence loss once after a delivered source exceeds its setup expected_interval_ms; the default is policy data. It stays down until a new delivery and does not infer startup loss or interrupt StopIntake drain. Zero disables detection for send-on-change sources; authenticated GET /status explicitly reports disabled. All three smoke cases select 500 ms; both tutorials and READMEs explain gap, still-down and recovery.
Validation: architecture guard PASS; format and all-target clippy -D warnings PASS; 10 parser/process tests PASS, including actual HTTP checks of no startup loss, one silence loss, persistent down, recovery and disabled status for both adapters. Both enabled installed-source tests fail only at the unchanged overlay UnsafeStorage WAL guard. Short/deep host smoke attempted for both loopback cases and the real Telegraf case (Docker enabled); all stop at the same mapping-history overlay guard before collection, so durable host outage/recovery is not claimed here. No engine edits, smoke runner edits, or storage override.

## Laptop re-check 2026-11-13 19:00, `adapters/telegraf-in` 106c739: MERGED
Format, lint, the three crates' tests and the guard pass. Smoke: `native-telegraf-in`,
`native-http-in` and `native-telegraf-in-server` (a real Telegraf 1.32.3 in Docker) PASS, short
and deep, including the outage step (silence reported as one loss, then recovered). Both
tutorial probes pass. No engine edits; package files read the run-time way. One fix by the
reviewer: the real-Telegraf fixture removes its own earlier container before starting again,
so it survives the restart the outage step makes.

## Laptop re-check 2026-11-13 22:30, `adapters/open-databases-out` 1cfabbb: NOT merged yet
Passes: merges cleanly onto main; format, lint, guard; all tests (after a fix to main's shared
test helper, e2be95e: an upgrade candidate now carries the package's data files, the fault the
builder reported); all nine loopback smoke cases, short and deep.
Real servers in Docker, one at a time: TimescaleDB PASS, MariaDB PASS, PostgreSQL PASS, MySQL
short PASS (deep was interrupted). The laptop ran out of memory twice during these runs, so
InfluxDB and SQL Server have not run and MySQL deep is unconfirmed.
Fails, for the builder:
1. QuestDB 8.2.2 real server: `native-questdb-server: down: delivery confirmation deadline
   exceeded`, short and deep, three runs, also with Docker's memory reset and with
   `verify_wait_ms` raised from 3000 to 10000. The loopback case passes. The package writes
   and then cannot read its own write back; look at how a write to a WAL table becomes
   visible to the verify query, on the real server, not the stand-in.
2. ClickHouse real server: "deadline elapsed", short and deep, one run only (memory was tight;
   cause not read). Reproduce before changing anything.
Plan: merge the branch without the QuestDB folder once InfluxDB, SQL Server and ClickHouse
have a clean run; QuestDB returns when item 1 is fixed.
### Batch 5 Result — caught up (2026-11-13 evening)
Merged origin/main 6de865c into adapters/open-databases-out; BUILT, caught up. Kept both lane texts, main's smoke runner and shared kyubi-http-sink endpoint/client/confirmed-post implementation. Shared sink documents read setup, delivery, versions, rating, SQL and policy through the standard runtime data API. Layout and layout policy are runtime documents too; Setup selects a reviewed package data key, never an independently opened path. Profiles inventory/map profile.toml for the host to pin; installed --profile-relative sessions use that document only. Explicit --profile PATH is restricted to package assembly/metadata and uses the existing bounded file reader. Updated the nine tutorials and probe to exercise reviewed/pinned layouts and packaged runtime profiles. Fixed the lane's fixture discovery to skip other families' new profile files without assuming they have a SQL base key. No engine changes or storage overrides.
Checks: format, all-target clippy -D warnings and adapter_agnostic PASS. All nine destinations PASS native replay/readable checks with both layouts (18 cases); all four profiles additionally PASS packaged-entry runtime checks with both layouts (8 cases). Real pinned TimescaleDB, MariaDB, QuestDB and ClickHouse PASS both layouts (8 cases), including independent point/time query 21/22/23 and unchanged logical count after reconnect/replay.
Remaining qualification limits: the five installed_sink_shared_contract tests stop at overlay UnsafeStorage. The three data_profiles_contract targets stop in main's unchanged kyubi-config/src/packages/qualification.rs rejects_dropped_shape helper: it copies only the executable into the upgrade candidate and omits inventoried profile.toml, so review returns NotFound before shape admission. All six data-profile replay/blocked targets pass with real installed packages. No shared suite edit or alternate host was used to hide either limitation. SQL Server's pinned image remains unavailable (Forbidden on its earlier pull); real SQL Server and Windows/laptop host smoke remain unproved here.
Scoped Rust totals: 45 passed, 8 failed, 0 ignored; the eight failures are the five WAL-storage refusals and three dropped-shape fixture failures above. The branch's earlier smoke change forwarded declared fixture credential environment to native metadata/preflight; main's runner is retained in full.

## Laptop re-check 2026-11-13 23:30, `adapters/open-databases-out` 1cfabbb: MERGED without QuestDB and ClickHouse
Real servers in Docker, short and deep: TimescaleDB, MariaDB, PostgreSQL, MySQL, SQL Server
and InfluxDB PASS. Layouts as data are in for all of them and for the webhook.
Left out of main (their two `connectors/` folders and tutorials are not merged; the code
they use stays): QuestDB (item 1 above) and ClickHouse, which failed "deadline elapsed" on
the real server in two separate runs, the second with memory to spare. Fix both on the
branch against the real servers, then say so; they are re-checked and added then.

## Laptop re-check 2026-11-13 22:50, `adapters/sql-rest-csv-in` 4a29ea6: NOT merged, does not merge
Main now holds the business lane's generic reader. This branch built its own crates under the
same names, so the merge conflicts file against file: `crates/native-http-json` (Cargo.toml,
lib.rs, main.rs, tests/conformance.rs, the connector README) and
`crates/kyubi-http-authorization/Cargo.toml`; also `kyubi-sql-sink/Cargo.toml` and
`native-mysql` main.rs and tests/conformance.rs against the database layouts merged tonight.
Two copies of one reader is rules.md 11 and 13. Fix on the branch:
1. Merge origin/main. Keep main's `native-http-json` and `kyubi-http-authorization` as they
   are; delete this branch's copies.
2. REST poll becomes a profile (a `connectors/` folder of data) over main's reader. If it
   needs a choice main's reader lacks, add that choice once to main's reader and say what it
   was in Result.
3. For `kyubi-sql-sink` and `native-mysql`, take main's side and re-apply only what SQL
   polling in needs.
4. Re-run your checks, say "caught up" again.
### Retained Batch 3 review fixes (2026-11-13)
1. All five source tests use the same portable `kyubi_source_process::conformance::qualify_smoke` helper as Batch 2. Simulator arguments use ordinary repository paths, not canonical Windows verbatim paths mixed with forward slashes. Every installed package now resolves, opens and Browses through the existing installed factory before the reference WAL is attempted. Windows execution remains required; this Linux environment cannot certify a Windows pass.
2. Deleted kyubi-plant-source/src/qualification.rs and its fixture-only feature/dependencies. There is one installer/factory/WAL qualification path in kyubi-source-process, with explicit case-owned transient credentials; the same helper changes were cherry-picked from Batch 2 without a merge. No production engine behavior changed.
3. Both SNMP cases supply KYUBI_SNMP_COMMUNITY as public fixture data. The smoke runner passes case credentials to installation/collection and the shared qualification cases. Its installed factory accepts only explicitly supplied fixture values instead of trying to resolve ambient user credentials. The enabled SNMP installed test now passes resolution/open/Browse and reaches the unchanged WAL storage guard, rather than failing package resolution. Both pinned snmpd and official MTConnect agent native probes pass without hand exports, including Browse and actual native reads. Real-probe lifecycle uses the declared prepare/cleanup commands and removes only its owned containers.
Validation: 19 codec/wire tests pass; scoped all-target clippy -D warnings, fmt --check, Python syntax, seven image/case declarations and declared credential references pass. All five enabled installed shared contract tests fail only at kyubi-source-process/src/conformance/installed.rs:93 with UnsafeStorage(filesystem="overlay"), after their positive installed preflight. Full SNMP short/deep durable host smoke still cannot run on this storage; no PASS is claimed for that or for Windows. The shared storage guard and conformance exercise are unchanged. Real equipment behavior remains outside these fixture checks.

### Batch 3 Result — caught up (2026-11-13 evening)
Merged origin/main 6de865c into adapters/plant-protocols-in; BUILT, caught up. Kept both lane texts and retained Batch 3 build/review results here; deleted the retired codex-cloud lane file. Shared Documents reads setup, policy, versions and rating through one standard runtime TOML data port. The same shared port reads MC devices, DNP3 objects, BACnet object aliases and SNMP protocol facts; protocol validators still reject invalid tables. DNP3 link addresses and MC monitor policy also use the selected runtime policy. No separate file loader or new engine edits. Updated the five tutorials/READMEs with the reviewed replacement path.
Checks: format, scoped all-target clippy -D warnings and adapter_agnostic PASS. Scoped suite: 24 passed, 5 failed, 0 ignored; all five failures are the unchanged installed-source qualification WAL guard, UnsafeStorage(filesystem=overlay), after positive installed preflight. All five native wire probes PASS. The added actual package review/install test proves a reviewed MC device table enables a new hexadecimal address in native Validate and that changing the pinned table is refused rather than falling back. Pinned snmpd and official MTConnect agent native probes PASS. The first real SNMP attempt exposed a fixture readiness race; its owned-container fixture now waits for the configured UDP bind rather than mere container liveness, and the real probe passes. No device writes were added.
Main's tools/smoke/run.py is retained byte-for-byte. The earlier branch edit passed case-owned fixture credential environment into installation/collection and shared qualification; the adapter probe still supplies that environment for metadata, and the existing installed shared helper resolves only explicit fixture values. Full short/deep durable host smoke and Windows execution still need the laptop's trusted storage; no storage override or shared-suite change was used to claim a PASS here.

## Laptop re-check 2026-11-13 23:45, `adapters/plant-protocols-in` 87e2b32: MERGED in part
Merged: BACnet, DNP3, Mitsubishi MC and MTConnect. Format, lint, tests and the guard pass;
their loopback smoke cases PASS, short and deep, including the outage step. The shared
qualification change (a source with a credential is qualified with explicit fixture
credentials) is merged with them.
Left out of main, fix on the branch:
1. SNMP (crate, connector and tutorial not merged). Its smoke case fails the shared contract:
   "Reference package could not be resolved". The qualification now wants fixture credentials
   as explicit case data, and main's smoke runner does not hand the case's credential to the
   qualification step. Say exactly what the runner must pass; do not edit the runner on the
   branch (lanes README item 5); the reviewer adds it on main.
2. The real MTConnect agent case (`native-mtconnect-server`, removed from smoke.toml on
   main): it reads the real agent, then the outage step times out. Stopping the fixture must
   make the server unreachable to Kyubi, and starting it again must work (the Telegraf
   fixture had the same class of fault: it left its container behind).
   `native-snmp-server` was not run.


### Retained SQL/REST/CSV branch results before this catch-up
### Batch 2 Result — caught up (2026-11-13 evening)
Merged origin/main 6de865c into adapters/sql-rest-csv-in; BUILT, caught up. Kept both lane texts and retained the old Batch 2 build/review results here; deleted the retired codex-cloud lane file. Shared polling documents and HTTP-reader documents now use the standard pinned runtime data API for setup, policy, versions, rating and profiles. SQL runtime treats the captured --profile-data argument as the compiled default; HTTP inventories/maps profile.toml and reads it through host-pinned data, never from an executable-relative path. Explicit --profile filesystem inputs are restricted to metadata/package assembly using the existing bounded reader. Record-reader JSON profiles are logical reviewed document keys, with no separate filesystem loader. Removed the old remote-deserialize limits bridge because main now provides Deserialize on those shared limit types. Next-Read positions, stable identities and the no-sealed-through contract gap remain unchanged: may repeat after a crash, never skips. No new engine edits.
Checks: architecture guard, format and scoped all-target clippy -D warnings PASS. Scoped suite: 52 passed, 8 failed, 0 ignored; every failure is the unchanged overlay UnsafeStorage guard (five source qualifications and three original sink qualifications). The extended actual installed HTTP-profile test additionally PASS: package review/install supplies the data envelope, Describe sees the selected profile identity, and editing the installed profile makes startup fail closed. All three explicit SQL engine profile metadata commands PASS without a mode environment. Real PostgreSQL/MySQL SELECT-only crash/replay probes PASS. SQL Server's previously Forbidden pinned image and Windows execution remain unavailable.
Main's tools/smoke/run.py is retained byte-for-byte. The old change was needed to pass declared fixture credentials to metadata/preflight as well as collection/qualification; main handles host credential environment, and SQL MySQL/SQL Server case metadata commands now select --poll-source plus their profile explicitly instead of depending on a mode environment. Normal MySQL source short/deep host smoke stops at the mapping-history overlay guard before collection; no durable host-smoke PASS is claimed. Tutorials and READMEs explain reviewed runtime replacements and assembly-only profile inputs.

### Batch 2 Result — caught up with the laptop merge review (2026-11-14)
Merged origin/main 1c01a7c. Main's native-http-json business implementation,
existing tests and kyubi-http-authorization are retained. Deleted the branch's
kyubi-http-json-reader copy and native-rest-in compatibility crate. REST poll is
only connectors/native-rest-in data over native-http-json: the single added
choice is `--signals`, a current-value source face reusing the existing header
resolver, fixed-origin GET transport and strict JSON mapping. Main's business
entry points remain unchanged. Captured signal profiles and entry arguments are
covered by the renamed installed-profile/tamper test; no engine registry or edit.
Took main's kyubi-sql-sink and native-mysql sink/layout implementation and reapplied
only SQL SELECT support, read-only source modules/dependencies and source entry
selection/tests. The existing native test probe now follows each case's declared
metadata/package command and inventoried entry arguments, including pinned data;
it no longer assumes one executable has only one mode. tools/smoke/run.py is main's.
Checks: pinned build, fmt, scoped all-target Clippy -D warnings and architecture
guard PASS. Existing business reader answer-key, shared business suite, profile
and runtime-document tests PASS. New signal native/process and reviewed-profile
tests PASS. SQL/CSV native process/restart tests, three SQL driver source probes,
six SQL polling unit checks and 18 shared SQL sink/layout tests PASS. Real pinned
PostgreSQL 16.4 and MySQL 8.4.3 SELECT-only crash/replay probes PASS.
Five installed source tests (CSV, REST, SQL and MySQL/SQL Server profiles) fail only
at the unchanged qualification WAL open, UnsafeStorage(overlay), after installed
preflight. REST short/deep normal smoke likewise stops at mapping-history before
collection; retained evidence /tmp/kyubi-smoke-d6k107l0 and /tmp/kyubi-smoke-6xdnjgjx.
Windows, durable host outage/smoke and real SQL Server remain unproved here. No
storage check, shared suite or runner was weakened. SQL/CSV remain "may repeat
after a crash, never skips" pending the main lane's sealed-through contract.

### SQL/CSV sealed-through follow-up (2026-11-14)
Status: BUILT, branch `adapters/sql-rest-csv-in`

Merged origin/main `573044d` (task 023), retaining main's HTTP POST-read transport
and context-table tests alongside this lane's signal reader and SQL polling tests.
SQL polling (PostgreSQL, MySQL, SQL Server profiles) and CSV now declare the versioned
sealed-through capability and an explicit position byte budget in their policy data.
Each nonempty batch carries the complete opaque resource checkpoint. Another Read
cannot advance it; only the exact receipt saves the offered positions. Wrong,
duplicate, unsolicited receipts fail closed. Close/EOF do not commit. Restart uses
only the host's verified WAL resume token; a saved local cache cannot get ahead.
The reply budget reserves the token envelope before admitting sample bytes.

Passed: polling/CSV library tests (including multi-resource cumulative tokens,
no checkpoint before receipt, rejected/duplicate receipt, cache-versus-WAL resume,
and CSV multiline/rotation identities); actual process restart/receipt probes for
CSV and all three SQL engines; shared `exercise_replay` for CSV, PostgreSQL, MySQL,
and SQL Server through the real installed factory/process. The existing smoke
fixture composer now exposes a focused entry to that unchanged shared replay
exercise using InMemoryLogStore, so these checks run without bypassing any storage
guard. It tests kill before seal, restart after seal without a receipt, receipt
and shutdown, exact replay and no duplicate sealed observations. It is logical
receipt/replay proof, not filesystem crash durability proof. The original full
WAL-backed qualification remains unchanged.

Scoped all-target Clippy -D warnings passed for kyubi-poll-source,
kyubi-source-process, kyubi-sql-sink, native-sql-in, native-csv-in, native-http-json,
native-mysql, native-postgres and native-sqlserver. Source tutorials and READMEs now
say sealed-through, not next Read. Main's read-with-body behavior is retained.

Could not complete: the full CSV installed shared-source contract was attempted
and stops at `Open(UnsafeStorage { filesystem: "overlay", ... })` in the shared
suite. Full WAL-backed SQL/CSV replay, outage/crash durability and complete host
smoke need trusted local/block storage on the laptop. No unsafe-storage override
or qualification assertion was changed. Native Windows/PowerShell and real SQL
Server container checks were not run here; passing engine replay probes use the
owned independent protocol fixtures. Nothing claims a real-server baseline from
those fixtures.

Shared replay follow-up: backported the messaging lane's drain correction. Every
prefetched positioned batch is appended to the supplied log store before receiving
its receipt; shutdown no longer discards those events. Shared reply budgets and the
polling envelope reserve JSON escaping of opaque tokens (with a regression test).
The fixture composer also supplies a unique simulator owner. The four focused
SQL/CSV shared replay cases and polling/CSV library tests were rerun with these
changes; scoped Clippy and formatting pass. The storage/real-server/Windows limits
above still apply; this does not supply WAL filesystem durability proof.
