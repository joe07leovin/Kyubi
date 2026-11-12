# 015 — Outage logging is the engine's job: one gap per point, one heartbeat per source
Status: BUILT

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
