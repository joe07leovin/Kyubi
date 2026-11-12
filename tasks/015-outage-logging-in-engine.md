# 015 — Outage logging is the engine's job: one gap per point, one heartbeat per source
Status: DONE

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
Commit: `task-015-outage-logging-r2` (this revision commit; original evidence remains at task-015-outage-logging).
Changed: The first good reading recovers the source and clears down-since/heartbeats; missing channels retain their original gaps, while later outages seal new gaps for channels that returned.
Changed: Shared qualification requires a real process-loss step, sealed gap/heartbeat/recovery evidence and resumed values; every smoke source runs it through the same Factory and WAL ports. Anonymous declarations are admitted without resolving secrets; configured credential references remain refused.
Changed: Fixture policies and the existing reference server now match declared rate/sampling conditions; the transparent fault proxy preserves runtime spelling and handles deep Windows paths with owned-child teardown.
Changed: Smoke housekeeping emits one warning and continues when trimming is blocked or cannot reach its limit; standalone trimming still fails. No production adapter behavior, WAL framing or context packs changed.
Check output: Required seven-crate gate 911 PASS; explicit adapter_agnostic PASS; fmt and all-targets Clippy -D warnings on core/source-process/FINS/IEC104 PASS; focused shared/native qualification PASS.
Check output: 1000 channels/601 failed attempts seal 1000 gaps + 60 bounded heartbeats; after partial recovery with one point missing, the second outage seals exactly 999 gaps. Real source-port regression verifies up status and retained missing gap; frozen encodings PASS.
Check output: 19 Python checks PASS, including standalone lock/size failure, nonfatal smoke warning, deep-marker process loss and owned-child cleanup. Final Java/Docker smoke 14 PASS, 0 SKIP, 0 FAIL, both path depths, shared qualification + actual simulator outage/restart + independent consumption/WAL readback. Logs: %TEMP%/kyubi-015-r2-{tests-final,clippy-final,python-final,acceptance-final}.log.
Problems: Windows/simulators exercised; Linux/macOS and physical devices unverified. Existing user/demo state and roadmap-only commit cbd5a95 preserved.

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

Verdict: DONE (r2). Commit 6711880. Run here: fmt, workspace clippy, 911 tests in the seven crates,
adapter_agnostic, 18 smoke-tool tests, and the smoke run with Docker and Java: 14 PASS, 0 SKIP,
0 FAIL, volumes 33 -> 33. Fix 1: the first good reading recovers the source; a point that never
returns keeps its one gap and a later outage seals gaps for the rest (999 of 1000 in the test).
Fix 2: the shared suite runs a real process-loss step for every source, and the smoke run calls
the same suite. Fix 3: a blocked build clean-up is one warning line, the run continues.
