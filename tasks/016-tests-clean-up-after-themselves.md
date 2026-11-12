# 016 — Tests and builds clean up after themselves
Status: BRIEF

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

## Review
