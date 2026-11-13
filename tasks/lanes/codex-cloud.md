# Lane: Codex cloud
Branch: `lane/codex-cloud-batch-2` (based on `lane/codex-cloud-batch-1`)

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
Status: BUILT (based on `lane/codex-cloud-batch-1`; branch `lane/codex-cloud-batch-2`)
All three are sources on the source contract, polled. Every poll that fails is reported as
loss; a row or line is read once (keep the position the way the templates do); values keep
the time the far side gives them where it gives one. Read-only: never write to the far side.
A batch of three, not five, to reach the round number.

| # | Adapter | Folder name | Real server for the second smoke case |
|---|---|---|---|
| 1 | SQL polling in (PostgreSQL, MySQL, SQL Server; reuse the batch 1 drivers and shared crate) | `native-sql-in` | the batch 1 images |
| 2 | REST poll in (HTTP GET, JSON, one value per declared path) | `native-rest-in` | none; loopback only |
| 3 | CSV files in (a watched folder, one row per reading, a file is read once) | `native-csv-in` | none; a temp folder |

Shared neutral consuming-source support: `crates/kyubi-poll-source` (cursor handoff and lifecycle only). Qualification uses the existing kyubi-source-process helper.

## Batch 2 Result
1. SQL polling: source-v4, one immutable event row per JSON reading, actual server release admission, source timestamps, SELECT-only polling via added read methods on the existing Batch 1 drivers (no driver copies). Atomic local positions/file lease and next-Read handoff live in the existing shared crate. Immutable contiguous keys from 1 are required; a missing key fails instead of being skipped. Three reused wire simulators, three pinned real-server cases, README and tutorial. All three process replay probes PASS; real PostgreSQL 16.4 and MySQL 8.4.3 PASS with SELECT-only source_reader accounts. Contract gap (lane rule 4): no "sealed through" acknowledgement; approved interim semantics are "may repeat after a crash, never skips", committing only on the following Read and retaining stable table/key bytes.
2. REST polling: source-v4, bounded GET-only transport and strict JSON projection reused from the existing implementation; no new HTTP client/parser. Declared root/array/escaped pointers, bounded snapshot pages, source Unix-millisecond timestamps, optional bearer references, verified TLS, explicit numeric-loopback HTTP fixture only, no redirects/retries. Every failed poll is explicit; pending oversized values are not dropped. Loopback, smoke, README and tutorial PASS, including HTTP failure, malformed/ambiguous JSON, missing paths and reply-budget tests. Peer application release remains unannounced.
3. CSV polling: source-v3, immutable UTF-8 header CSV folder, full-file hash and physical record start line identity, multiline/CRLF support, exact field strings and optional original timestamp. Does not write, delete, rename or mark an input; reuses the shared cursor/handoff instead of copying it. Folder simulator, smoke, README and tutorial PASS. Tests cover crashes, next-Read advancement, changed versions, malformed headers/time and lost inbox. Contract gap (lane rule 4): no "sealed through" acknowledgement; approved interim semantics are "may repeat after a crash, never skips", committing only on the following Read. Producer retains immutable published inputs.
Validation: preflight, cargo fmt --check, scoped all-targets Clippy -D warnings PASS. Full scoped attempt: 35 PASS, six WAL failures; added root-pointer coverage and final targeted run: 36 PASS with those six already diagnosed checks explicitly filtered. All five walkthrough cases PASS. Real PostgreSQL/MySQL replay probes PASS without remote writes by the adapters. New dependency licences audited: permissive MIT/Apache/BSD, no GPL family. Engine unchanged. Three adapter commits on the stacked Batch 2 branch.
Could not run here:
- The unchanged shared source exercise for native-sql-in, native-rest-in and native-csv-in fails when opening its reference WAL in the reference WAL: UnsafeStorage, filesystem overlay. It remains enabled. All three unchanged Batch 1 SQL sink shared-contract regressions fail at the same WAL guard in kyubi-sink-process/src/conformance.rs; they also remain enabled.
- REST short/deep ordinary CLI smoke builds successfully, but fails while sealing mapping-history on overlay. Other full CLI smoke cases are not claimed. All declarations and exact image pins validate; complete WAL/outage/rate/replica checks remain for trusted local storage.
- SQL Server real-container validation remains unavailable: its pinned Batch 1 image pull was denied with Forbidden and the image is not installed. TDS loopback replay is verified. No TLS or storage guard was weakened.
- GitHub API was Forbidden during Batch 1. The Batch 2 branch push and stacked PR attempt are reported in chat; no main push or merge.


## Review

### Review fixes — Batch 1 (2026-11-13)
1. Removed incompatible sqlcmd `-h -1` from probe, initialize and observe; retained `-y 0` for untruncated evidence. Observer ignores non-data header rows. Real SQL Server still cannot run here: pinned image pull fails with `Forbidden`; laptop re-run remains required.
2. Smoke cases now declare their fixture credentials in case-owned `environment` data, separately for loopback and real servers. The existing smoke runner passes that same environment to installation, collector and shared qualification. No real secrets or hand exports are required.
3. Replaced the five tutorials with adapter-specific Windows PowerShell commands, permissions, query examples, expected values and failure behavior.
4. Added default declared `readable-evidence-v2` alongside the original evidence shapes. SQL companion tables commit atomically with evidence and use the same log/position primary key. Separate signed, exact unsigned, floating, boolean and text columns retain type; timestamps and quality stay nullable when absent. InfluxDB writes a readable measurement and evidence at source time (observation time only when no device clock exists); webhook includes the same readable JSON plus its evidence identity. No asset, semantic kind, measure, unit or sort is invented: those context fields are absent from delivered raw records. Generic record kind is retained.
Validation: real PostgreSQL 16.4, MySQL 8.4.3 and InfluxDB 2.7.11 query probes return temperature values 21/22/23 over the declared time range, after duplicate delivery, with exactly three evidence and three readable rows. The webhook loopback query returns the same three typed values once each. New deterministic fixture and query checks are reusable scripts beside the shared tests. Scoped fmt/clippy and 27 tests pass; all five enabled installed sink contract tests still fail only at the unchanged overlay WAL guard. Full host smoke still requires supported WAL storage; Windows execution and real SQL Server confirmation remain for the reviewer. No production engine edits.

### Review fixes — Batch 2 (2026-11-13)
1. Removed the custom qualification path. All three installed source tests call `kyubi_source_process::conformance::qualify_smoke`, which starts the declared peer using ordinary repository paths (no Windows verbatim-path/forward-slash mixture), then uses 018's `install_native` and `qualify_cases`. It checks installed resolution/open/Browse, including explicit fixture credentials, before opening the reference WAL. Linux now reaches only the unchanged overlay guard for all three. Windows execution remains required; it cannot be performed in this Linux environment.
2. Deleted kyubi-sql-sink/src/source_qualification.rs. CSV and REST have no SQL crate dependency. Neutral next-Read cursor/lifecycle code moved once to the named kyubi-poll-source crate; SQL-specific row ports and all three existing drivers remain where they were. The source probe moved to kyubi-source-process tests. No alternate factory or WAL exercise remains.
3. CSV smoke's readiness regex was double escaped: it truncated folder names at backslashes or the letters r/n. Corrected all Batch 2 readiness expressions; the independent native probes now assert full endpoint capture. Literal Windows and Linux paths containing spaces, r/n and backslashes validate. CSV replay/source-time checks pass. Full short/deep host smoke still requires supported WAL storage and is not claimed here.
4. SQL cases declare their own username/password fixture values, including the distinct SQL Server password. The shared smoke runner and qualification helper use only those explicit case values; no hand exports. SQL Server source fixture commands also drop the incompatible sqlcmd -h/-y combination.
Validation: scoped fmt and all-target clippy pass. PostgreSQL and MySQL real source probes pass with read-only source_reader accounts and byte-identical crash replay; SQL Server remains blocked by the pinned image pull's Forbidden response. The three installed source checks resolve/open/Browse successfully, then are refused by the unchanged overlay WAL guard. All original sink regression checks remain enabled; their WAL limitation is unchanged. 47 scoped non-WAL adapter/support tests pass. Source-process lib checks: six pass; the unchanged thousand-channel outage test is refused by the same overlay guard (outage.rs:161). Session checks are reported separately below. Inherited Batch 1 fixes were cherry-picked onto this branch without a merge. No production engine edits; shared source-process changes are qualification/test tooling only.

Source-process session validation: 25 pass; shared_qualification_requires_a_real_process_outage_and_sealed_recovery is blocked at the unchanged overlay WAL guard (tests/session.rs:1228). No production process code changed.
