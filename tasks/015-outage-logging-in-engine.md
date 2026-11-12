# 015 — Outage logging is the engine's job: one gap per point, one heartbeat per source
Status: REDO

## Brief
Goal: owner decision 2026-11-12 (CHANGELOG.md). An outage must not make the log grow without
bound. Found by hand tests: FINS/UDP sealed 90 gap sets per point in 10 s, IEC 104 49 records
in 9 s, PLC4X two identical sets for one outage. "No silent data loss" stays true.
Change:
1. The host (crates/kyubi-source-process, `Running::gaps_for` and the event path in lib.rs)
   owns one outage state per source. The first loss (failed open, lost session, silence) seals
   exactly one DataGap per channel with its cause and last_seen. While that outage is open,
   further failed attempts and repeated loss reports seal nothing; the first cause stands.
2. While down, one "still down" source-lifecycle record per source every heartbeat interval
   (a new SourceTransition code appended, never renumbered): source, cause, since, attempts.
   The interval is source policy (config/source-process-defaults.toml, overridable by the
   package manifest), never a literal.
3. Recovery: the first good reading per channel closes its gap as today, and one "recovered"
   lifecycle record per source is sealed. A channel that never returns gets no further record.
4. Packages only report loss and return. Remove per-attempt gap generation wherever a package
   or its bridge does it (FINS, IEC 104, the PLC4X path, OPC UA's own gap heartbeat); the
   OPC UA `gap_heartbeat_s` setting becomes the shared policy. Zero protocol names in the host.
5. Unchanged: Downtime, Overflow, EncodeFailure and Reconfiguration gaps, and the WAL framing.
   History recovery plans one job per outage, not one per repeated gap.
6. Readers: `read` prints "source X still down since T (n attempts)"; `status` shows down
   since; Kokonoe JSON and Sparkplug publish the gap once.
7. Contract suite and smoke run: every source case gains an outage step (simulator stopped for a
   time set in tools/smoke/settings.toml): exactly one gap per channel, heartbeats no more than
   duration / interval + 1, values resume, `verify` OK. Both path depths.
Don't: the error code library (next task), new adapters or drivers, context/ files, data/,
tools/local-demo.ps1, history recovery beyond step 5. No partial slice.
Check (rules.md env vars; on this 16 GB machine build first, start Docker only for the smoke):
- `cargo fmt --check`; clippy -D warnings on touched crates
- `cargo test -p kyubi-core -p kyubi-source-process -p kyubi-bin -p kyubi-fins -p kyubi-iec104
  -p kyubi-connectors -p kyubi-mqtt`, including a new test: 1000 channels, a failed reconnect
  every 100 ms for 60 s of test time seals exactly 1000 gaps plus the bounded heartbeats
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `python tools/smoke/run.py` with Docker and Java: 14 PASS, 0 SKIP, 0 FAIL, outage step included

## Result
Commit: `task-015-outage-logging` (this task commit).
Changed: Host-owned outage state seals one gap/channel with its first cause, bounded source heartbeats (codes 4/5 appended), and one recovery; read/status expose down-since evidence.
Changed: Source-wide adapter loss reports replace retry gap floods; shared outage_heartbeat_ms policy/manifest seed replaces native gap_heartbeat_s; slow exchanges do not block heartbeats.
Changed: One full-window history job per gap waits for the first sealed good live reading, indexed by channel; bad/backfill values cannot close it. Health records preserve gateway readback/epochs.
Changed: Updated stale architecture assertions/descriptor fixtures; every smoke source gets an outage step. Documented QoS1 crash replays are counted and must retain identical metric evidence; raw receipts remain available.
Check output: fmt and affected-crate all-targets Clippy -D warnings PASS; required seven-crate gate 909 PASS; explicit adapter_agnostic (1), gateway observation regression (1), Python runner contracts (10) PASS.
Check output: 1000 channels / 60 s test time / 601 failed attempts seal exactly 1000 gaps + 60 source heartbeats; original frozen encodings PASS.
Check output: Final Java 21 + Docker smoke: 14 PASS, 0 SKIP, 0 FAIL; both path depths, one gap/channel/outage, bounded heartbeats, resumed values, independent consumption, kill/restart and verify. Evidence: %TEMP%/kyubi-015-final-smoke.log and owned kyubi-smoke-* folders; containers removed.
Problems: Windows/simulators only; applied dev source candidates need outage_heartbeat_ms. User state, context packs and WAL framing unchanged.

## Review
Verdict: REDO (r1). Commit 907dbd4. fmt, clippy, 910 tests and adapter_agnostic pass here. Smoke not
re-run: fix 1 is a silent-loss bug the smoke cannot see, so the verdict does not depend on it.
Fixes:
1. Silent loss after a partial recovery. outage.rs keeps the outage open until every channel
   returns, and `loss()` seals nothing while it is open (its own test asserts this, lines 196-206).
   One point that never comes back (deleted tag, bad address) leaves the source "still down" for
   ever, and every later outage seals no gap for the channels that had returned. Brief step 3: the
   source is recovered on the first good reading after the loss (seal Recovered, heartbeats stop);
   channels not yet back keep their one open gap and get no further record. A later loss is a new
   outage: one gap for every channel not already open. Test: 1000 channels, one never returns,
   second outage seals exactly 999 gaps; no heartbeat between the outages; status shows up.
2. Brief step 7: the shared contract suite (kyubi-source-process/src/conformance.rs) has no outage
   step; only a fixture session test does. Add it there so every installed package runs it.
3. From 016: when tools/trim_build.py cannot take the Cargo lock or cannot meet the limit, the
   smoke run prints one warning line and continues; run alone it still exits non-zero. Test both.
