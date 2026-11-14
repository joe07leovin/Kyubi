# 023 — Sources are told "sealed up to here"
Status: DONE

First: 022 (names leave the code) is built and reviewed before this task starts. Do not start
this while 022 is not DONE.

## Brief
Goal: WANT 2a3a3d, whole item. A source that takes from a queue, table or file confirms to the
far side only what is already sealed in the log, so a crash loses nothing and repeats nothing.
Change:
1. Source contract (kyubi-core, neutral types only): a Read batch may carry one opaque, bounded
   position token chosen by the package. After that batch is durably sealed, and never before,
   the host tells the package "sealed through <token>" (before the next Read, and at StopIntake
   and Close). A package that does not declare the capability never receives it and runs as
   today. Declared in the manifest and announced through the existing version labels, so an
   older package still installs and runs.
2. One source of truth: the token is sealed in the log with the batch it belongs to. At Open the
   host gives the package the last sealed token for that connection, read from the log; there
   is no second store that can disagree with the log.
3. The package's duty, checked by the suite: it confirms to the far side, or moves its own
   stored position, only up to the sealed token; after a restart it resumes from the token the
   host hands it.
4. `template-source` gains a second mode with its own small loopback queue that redelivers
   whatever was not confirmed, and the shared source suite gains, for every package that
   declares the capability: a kill between read and seal loses nothing; nothing is confirmed
   to the far side before it is sealed; after a restart a sealed record is not sealed twice; an
   oversized or malformed token is refused with its cause; a package without the capability
   passes unchanged.
5. `status` and `read` show, per source that uses it, the time of the last "sealed through".
Reuse (rules.md 11, 13): the existing Read / StopIntake / Close lifecycle, the log's own batch
sealing and recovery, 018's install-and-qualify helper and version labels. No second position
store, outbox or harness; the token is opaque to all shared code.
Don't: adapters on the `adapters/...` branches or tasks/lanes (they adopt it after); any
destination; the business reader; history reads; claiming "exactly once" for a far side that
cannot replay (that package keeps "may repeat, never skips" and says so).
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test` for every touched crate, including each case in step 4 by name, and every
  existing source package passing the unchanged older cases
- `cargo test -p kyubi-core --test adapter_agnostic` passes; smoke `template-source` PASS at both
  depths in both modes
- Tutorial (rules.md 12): docs/tutorials/023-sealed-through.md — fill the queue, stop Kyubi
  hard part-way, start it again, count: none missing, none twice
- Result lists every file changed outside kyubi-core, the host and the template, one reason each

## Result
Commit: task-023-transport-recovery (follow-up; original implementation 15cad0c).
Changed: follow-up keeps socket reset/EOF during reads and durable confirmations recoverable; frame overflow and malformed UTF-8 stay terminal. Original: optional versioned, bounded replay tokens; one atomic readings/position append and durable receipt; WAL-only ownership-bound resume; confirmation before further reads/stop/close; status/read times; setup probes inspect without acknowledging new queue items.
Checks: follow-up fmt PASS; source-process/template-source and native SQL client Clippy all-targets -D warnings PASS; source-process/template-source lib+tests PASS; reset/oversize/malformed classification and shared adapter guard PASS. Original implementation gates recorded in 15cad0c.
Proof: shared outage/WAL suite now also drives real far-side socket loss during Read and SealedThrough, with bounded gaps, heartbeats, recovery and durable receipts; both regressions PASS. Original: kill-before-seal redelivery, sealed-before-receipt restart without duplicate sealing, independent far-side confirmation, subscription final-drain ordering, oversized/malformed refusal, terminal normal-source refusal and failed-append/foreign-ownership isolation PASS; capability-declaring packages now require a replay fixture in shared qualification.
Smoke/tutorial: follow-up native-postgres loopback PASS short/deep, through both source feeds, cuts and restart. Original: template-source, template-source-queue and existing PLC4X/Modbus PASS short/deep; queue proof 46/41 readings, none missing/twice. docs/tutorials/023-sealed-through.md followed through the actual setup/apply/collector/restart path; counts vary with timing.
Outside: Cargo.lock — template's direct WAL test dependency; crates/kyubi-config/src/packages.rs — absent optional capability in the existing manifest fixture.
Outside: crates/kyubi-fins/src/package.rs, crates/kyubi-iec104/src/package.rs — explicitly absent replay declaration; crates/kyubi-fins/src/tests.rs, crates/kyubi-iec104/src/tests.rs — absent resume in existing Open fixtures, preserving their wire bytes.
Outside: crates/kyubi-connectors/src/opcua/package.rs — absent declaration and explicit Unsupported receipt operation; crates/kyubi-connectors/tests/architecture.rs — merged family inventory/dependency guards, not a protocol change.
Outside: crates/kyubi-tui/tests/support/operate_fixture.rs — absent timestamp in status fixtures; tools/smoke/run.py — replay fixture selection, isolated post-qualification queue and independent sequence proof using the existing harness; docs/tutorials/023-sealed-through.md — required operator walkthrough.
Limits: native Windows and disposable loopback peers verified; physical devices and Linux not exercised. Non-replay sources retain their previous semantics; no destination, business reader or history implementation changed.

## Review
Verdict: DONE (reviewed 2026-11-14 on the laptop, commit 15cad0c)
- fmt, workspace clippy -D warnings, the guard, and tests of every touched crate pass, plus the
  source packages merged on 2026-11-13 (push, plant, Telegraf, HTTP push, BACnet, DNP3,
  Mitsubishi MC, MTConnect) unchanged.
- Smoke PASS, short and deep: template-source, template-source-queue ("40 / 44 readings, none
  missing, none twice" after a cut and a hard stop), and older sources HTTP push and BACnet.
  The tutorial is that queue case; its output matches.
- Design as briefed: a batch and its position are sealed in one append, the package is told
  only after that seal, and on Open the position comes from the log (record type 16); no
  second store. A package that does not declare it runs as before.
- Reviewer's note, not a fault of this task: six tests failed in my review folder until its
  files had Unix line endings (the Python fixture and the saved screens are compared byte
  for byte). The repository needs a line-ending rule; it is on the clean-up list.
Found after the review, 2026-11-14 morning (reviewer; fix before 024 continues):
- Destination smoke cases feed from `connectors/template-source/smoke.toml`, which now has two
  cases, so every such case also runs the queue source through its cut, kill and restart.
  `native-postgres` (loopback) then failed three runs out of four with "deadline elapsed".
  The collector log shows the feed, not the destination: `device template-source: source
  operation rejected: Budget` in one run and `device template-source-queue: source
  configuration error: ... Configuration` after three `connect failed` lines in another,
  each ending in DeviceFailed. `native-mysql` and `native-sqlserver` passed in the same batch,
  so it is a race, not a constant. My review ran the two source cases alone and missed it.
  Find why a restarted feed source ends in Budget or Configuration, fix it in the source or
  the host (not by loosening the smoke case), and add the failing sequence to the shared
  source suite. Evidence folders on the laptop: kyubi-smoke-g17_waqw, kyubi-smoke-epzqd9fe.
Re-checked 2026-11-14 10:50 after the builder's fix 0d88a84: DONE
- `native-postgres` (loopback, fed by both template sources) PASS three runs in a row, short and
  deep; it failed five of six before. template-source, template-source-queue and native-mysql PASS.
- Baseline of main at 9e1ef33, run in five pieces on the laptop: fmt, workspace clippy -D
  warnings, the guard, and 1,817 tests pass. Two tests time out when the laptop is busy and
  pass alone: four cases in kyubi-source-process tests/session.rs (30 of 30 alone, twice) and
  native-http-json `every_sap_part_reads_its_records_exactly_through_next_links` ("plugin
  process timed out"). Timing-sensitive tests, on the clean-up list.

