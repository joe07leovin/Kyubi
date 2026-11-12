# 016 — Tests and builds clean up after themselves
Status: DONE

Order (owner decision 2026-11-12): this goes before the 015 fixes. 015 stays REDO and is the
current task again as soon as this one is DONE.

## Brief
Goal: owner decision 2026-11-12. The dev disk filled up (6 GB free) from three leaks; none of
it was user data. Disk use by tests and builds must stay bounded without anyone cleaning by hand.
Found: 69 orphan Docker volumes (12 GB), 438 `kyubi-*` folders in the OS temp folder (4.7 GB),
and a 43 GB `target/` of which 17 GB was untouched for three days.
Change:
1. Containers: wherever a test, test helper or smoke step removes a container it started
   (tools/smoke/cleanup_container.py, crates/kyubi-connectors/tests/support/opc_plc.rs and any
   other), remove its anonymous volumes with it. Only what the run itself created, found by its
   own name or label. Never a global prune: the owner's demo and openMAINT containers and
   volumes must survive.
2. Temp folders: a smoke or test run removes the temp folders it created when it passes. On
   failure it keeps its own folder as evidence and prints the path. At start, the smoke run
   removes its own leftovers older than a retention time.
3. Build folder: one small cross-platform tool (Python, in tools/) that brings `target/` back
   under a size limit by removing stale build output of this workspace's own crates, without
   rebuilding third-party crates and without touching a build that is running. The smoke run
   calls it at start; it can also be run alone and prints what it freed.
4. Retention time and size limit live in tools/smoke/settings.toml. No literals in code.
5. Nothing here may delete outside `target/`, the run's own temp folders and the run's own
   containers and volumes. A test proves it: foreign folders, containers and volumes placed
   beside the run's own are still there afterwards.
Don't: data/, WAL folders, tools/local-demo.ps1, credentials, engine or adapter code, Cargo
profile settings, the 015 fixes.
Check (rules.md env vars; build first, start Docker only for the smoke):
- `cargo fmt --check`; clippy -D warnings on touched crates; tests for touched crates
- `python -m pytest tools/smoke` (or the existing test_run.py runner) passes, step 5 test included
- `python tools/smoke/run.py` twice with Docker and Java: 14 PASS both times; after the second
  run the count of Docker volumes and of `kyubi-*` temp folders is no higher than after the first
- the build tool run alone on a `target/` above the limit ends below it, and the next
  `cargo build` recompiles no third-party crate

## Result
Commit: `task-016-cleanup` (this task commit).
Changed: Every explicit fixture-container removal now includes anonymous volumes; ownership names/labels remain mandatory, with no prune and no named-volume removal.
Changed: Successful smoke/rehearsal temp folders are removed after teardown; failures print and retain evidence. Smoke leftovers expire by workspace marker, age and inactive lease; Windows deep paths and links/junctions are handled safely.
Changed: tools/trim_build.py runs standalone and at smoke startup; Cargo profile locks protect active builds, only stale workspace artifacts/hard-linked public outputs are trimmed, and dependency caches stay intact. Limits/retention live in settings.toml.
Check output: cargo fmt --check; kyubi-connectors and kyubi-bin all-targets Clippy -D warnings PASS; 238 connector tests PASS (Docker disabled for the Rust gate).
Check output: 16 Python safety/runner tests PASS, including real Docker anonymous-volume cleanup and foreign container/volume survival, foreign folders, active leases, deep paths and junction refusal. Changed Python entry points compile; empty target reports zero.
Check output: Standalone above-limit target trim finished below the 32 GiB limit; the next aggregate smoke build reused 454 artifacts with zero third-party rebuilds. Evidence: %TEMP%/kyubi-016-trim*.log and kyubi-016-build.{log,jsonl}.
Check output: Two Java/Docker smoke runs: 14 PASS, 0 SKIP, 0 FAIL each; volumes 33 -> 33 -> 33, kyubi-* temp folders 227 -> 227 -> 227. Evidence: %TEMP%/kyubi-016-final-smoke-{1,2}.log and kyubi-016-final-counts-{1,2}.json.
Problems: Unmarked legacy folders are preserved. Windows exercised; Linux/macOS and separate legacy rehearsal bodies were not rerun. User data, demo state, engine/adapter code and 015 fixes untouched.

## Review
Verdict: DONE (r1). Commit 2c5bf79. Run here: fmt, clippy (kyubi-connectors, kyubi-bin), 238
connector tests, 16 Python tests with the Docker safety case switched on, trim alone (34.4 GB ->
under the 32 GiB limit), and the smoke run twice with Docker and Java: 14 PASS each, volumes
33 -> 33 -> 33, smoke temp folders 179 -> 179 -> 179, the owner's four containers untouched.
Carried to 015 as fix 3 (small, not worth its own round): tools/trim_build.py exits 1 when
another build holds the Cargo lock (an IDE check is enough) or when the limit cannot be met
from stale files, and run.py then aborts before any case. Housekeeping must not stop the run.
Left as found: folders and volumes from before this task carry no marker and are not removed.
