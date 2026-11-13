# Lane: data and plant
Branch: `adapters/databases-out`

## Batch 1 — databases out (WANT 2a3a7)
Status: BRIEF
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
1.
2.
3.
4.
5.
Could not run here:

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
