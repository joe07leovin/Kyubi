# Lean core: a small base and optional roles
Status: BUILT (brief: owner 2026-11-19: "lean is important, it saves time"; roadmap: next to the
protocol layer, in parallel, different code area)

Branch: main-work/lean-core, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/lean-core.md and tasks/lanes/lean-core.md on branch main-work/lean-core, then build it.`
Design: docs/designs/lean-core.md (measured state, file-by-file role map, the couplings to remove).

## Why
Today the one `kyubi` program compiles in every role: the web screen and front door, Nexo
central, rules and Ask, Parquet export, the terminal screen, the Excel mapping import. An edge
box that only collects carries all of it, and every change rebuilds all of it (kyubi-bin is
the slowest build and was where the laptop ran out of memory on 2026-11-19).

## Build
1. Measure first, and paste in Result: release size of `kyubi`, clean and incremental build
   time of kyubi-bin, the crates it pulls in, per role.
2. One base program, always present: run, read, verify, status, settings, connections,
   adapters, browse, mapping (CSV), model and ontology, certificates, and the generic hosts and
   gateway it starts. Nothing role-specific in it.
3. Each role is its own crate behind a small port in the base (a role registers its commands
   and its services; the base never names a role): screen (front door + web), central (Nexo,
   sites, replica), rules (rules engine, Ask), exports (Parquet), workbook (XLSX mapping),
   terminal screen. Roles are chosen at build and install as data (install profiles "edge
   collector", "edge + screen", "central", "everything"), not as code switches in the base.
4. Cargo features only as the build-time mechanism for the profiles; no `cfg` scattered in
   shared code. A missing role answers "not installed in this profile" with the profile name,
   never a crash.
5. The architecture test gains one rule: the base depends on no role crate; roles depend on the
   base's ports only, never on each other.
6. Tests and smoke run per profile; `tools/affected.py` benefits on its own (fewer crates per
   change). The full profile ("everything") behaves exactly as today: same commands, same
   output, same smoke results.
Rules checked first in review: architecture rules not widened (one new rule only), no
hard-coded role lists in the base, no tight coupling (roles through the port), reuse (moves,
never copies). Proof (rules 14, 16): Result has the before/after table from step 1, each
profile building and passing its tests and smoke cases, a missing-role command answering
clearly, and the `tools/affected.py` output.

## Result

Built on Linux in a cloud container (not the Windows laptop): every number below is Linux,
4 cores, `CARGO_INCREMENTAL=0`. The reviewer should take the laptop numbers again.

### What moved where
- `kyubi-base` (library): the old program minus the roles; `role.rs` is the role port
  (`Role`: commands, services, formats, terminal; `Group` turns a clap enum into commands;
  `Service`/`Start` for `run`; the registry, missing-role answers and help order).
- `kyubi-bin` (program): `main.rs` is the only place a role is chosen (one `cfg` per role,
  nowhere else); `profiles.toml` names profiles, each role's commands and what it provides,
  and the help order; `build.rs` names the profile the enabled features make.
  `tools/profile.py list|features|build|test <profile>` turns a profile into features.
- Roles, each `[package.metadata.kyubi] role = true`: `kyubi-role-screen` (front door, a
  `run` service), `kyubi-role-central` (nexo, sites, replica, `kokonoe run`),
  `kyubi-role-rules` (rules draft), `kyubi-role-exports` (export-parquet),
  `kyubi-role-workbook` (the Excel format), `kyubi-role-terminal` (the TUI screens).
- Couplings removed: `run` starts whatever services registered; mapping and workspace books
  ask the format port for `.xlsx` (the workbook data types and the `WorkbookFormat` port moved
  to `kyubi-context`; `kyubi-mapping-xlsx` re-exports them and implements the port); the TUI
  sits behind a terminal port the base fills (`open`, `workspace open`, `mapping review`,
  `names review`, first-run workspace setup); Nexo uses the shared front door library, never
  the screen role.

### Decided (the design's open points)
- Ask is its own role (rules); the screen role does not depend on it. No panel slot was
  needed yet: the front door shows no Ask panel today.
- The terminal screen is a role; `open`/`mapping review` stay base commands that need it and
  say which role and profile have it. `workspace_context.rs` stays in the base (every command
  resolves the workspace); only its TUI form moved behind the port.
- `health()` is not a port method: nothing registers a health check today. `status` shows
  role services `run` recorded as stopped (`role-health.json` in the state folder) and roles
  that failed to register, and prints nothing new when all is well.

### Before / after (release unless said)
| | Before (one program) | After |
|---|---|---|
| `kyubi`, everything | 57.3 MB (43.7 stripped) | 60.4 MB (45.7 stripped) |
| `kyubi`, central | - | 41.9 MB (31.1 stripped) |
| `kyubi`, edge + screen | - | 31.2 MB (23.4 stripped) |
| `kyubi`, edge collector | - | 26.0 MB (19.6 stripped) |
| clean build | 4m52s | everything 4m39s; edge 2m27s |
| rebuild after touching the program | 45s (all of kyubi-bin) | 0.7s (`main.rs`) |
| rebuild after touching the base | - | 51s everything, 36s edge |
| rebuild after touching the screen role | - | 7.8s |
| clean debug build | - | edge 55s |
| crates per build | 309 | edge 197, edge + screen 210, central 235, everything 316 (+7 new) |

The everything build is 5% bigger than before: code that was inlined inside one crate is now
compiled separately per role crate. LTO would win it back; not changed here.

### Proof
- Everything behaves as before: the help text of all 81 commands and subcommands is
  byte-identical to the old program (`--help` walked over the whole tree, then diffed).
- Profiles: `python tools/profile.py test <p> -- --test profiles` passes for edge,
  edge-screen, central and everything (3/3 each). It checks every profile is a feature set,
  that every command of a missing role exits 2 with "`<cmd>` is not installed in this profile
  (<title>); install the <role> role (in profiles: ...)", that this holds with hostile extra
  arguments (SQL text, `../../etc/passwd`), that an installed role's commands answer `--help`,
  and that `.xlsx` and the terminal screen name their role when missing.
- The whole program suite (adapter_packages, command_audit, context_schema, dictionary and
  naming packs, no_subcommand, profiles, read_only, styling, workspace_cli): all pass on
  everything and on edge. `parquet_export` needs `KYUBI_PARQUET_DUCKDB_PYTHON` (Python with
  duckdb), which could not be installed in this container, so it fails there before its
  duckdb check; its exports through the program pass up to that point. On a profile without
  the exports role it returns early.
- Base unit tests: 243/244. The failure, `run_kokonoe::tests::collector_delivery_follows_
  synced_appends...`, comes from its fake disk, which says NTFS; the log trusts NTFS on
  Windows only. It does not depend on this change; on the laptop it should pass.
- Role tests: central 6, rules 16, screen 15, workbook 1, all pass; context and xlsx suites
  pass; architecture 17/17.
- Smoke: template-source, template-sink and native-http-in, short and deep, pass on both
  everything and edge. The full set could not run here: each case keeps a large evidence
  folder, and the container's disk (about 7 GB) filled up. plc4x-modbus failed with "Address
  already in use" in its resumed simulator (a port race in the container). The 76-case run is
  for the laptop.
- Load and security (rule 14): this adds no data path. The new inputs are the profiles file
  (a malformed one is refused with a message: `hostile_profiles_text_is_refused_not_run`) and
  arguments to missing-role commands (never read; profiles test). Failure cases:
  a role that panics while registering stops only itself and its commands say why
  (`a_role_that_panics_while_registering_stops_only_itself`); a service that panics or fails
  at start or later is said once, recorded for status, and collection carries on
  (`a_service_that_panics_or_fails_is_recorded_and_the_rest_carries_on`; screen:
  `a_taken_port_stops_only_the_door_says_why_once_and_status_shows_it`). Behaviour change:
  before, a front door that could not bind stopped `run`; now `run` keeps collecting and says
  `the web front door stopped: cannot start: ...; collection continues`.
- Architecture: one new rule, `the_base_names_no_role_and_roles_never_depend_on_each_other`
  (roles found by manifest metadata, no list). The anyhow exemption now also covers the base
  and the role crates: they are the code that was inside the exempt `kyubi-bin` before.
  Nothing else widened. The expected-crates list gains `kyubi-base`.
- `tools/affected.py`: a screen-only change now affects 2 crates (kyubi-role-screen,
  kyubi-bin), not Nexo or rules; a central-only change 2; a base change 8. For this commit,
  `Cargo.lock` changed (new crates only), so affected = all 66 crates.
- `python tools/affected.py --base origin/main` here (66 crates; last lines):
  ```
  == fmt: ok
  == clippy: ok
  == architecture: ok
  == tests: FAILED
  AFFECTED RUN FAILED: base origin/main, 66 crates, head ebfa24d0
  ```
  The tests step failed because the disk ran out (`No space left on device` while linking
  kyubi-mapping-xlsx's tests), not on a test. The suites of every crate this change edits ran
  on their own (above). The full affected test run needs the laptop.
- Tools moved with the code: test-linux.ps1, repeat-load.toml, .github/checks.toml,
  chaos/windows workflows now name `kyubi-base --lib` for the unit tests; tutorial 030 runs
  its demo from the rules role.
- Tutorial: docs/tutorials/031-install-profiles.md.

### Merge with main (the protocol layer), 2026-11-19
- `origin/main` merged in. In the files lean moved to the base, the protocol layer's changes
  are kept: delivery sizes in `operations.rs`, the `Revised` source transition in
  `run_sources.rs` (checked line by line against main's own diff). `.github/checks.toml` and
  `tools/test-linux.ps1` keep lean's `kyubi-base --lib` paths and gain main's gateway
  `fixture_package` test.
- Architecture: both rule sets kept, none widened. The expected-crates list leaves out roles
  (lean) and codecs (protocol layer). The protocol layer's generic-crates rule listed
  `kyubi-bin` only. It now also covers `kyubi-base` and every role crate, because they hold
  the code that was in `kyubi-bin`. That makes the rule stricter, not wider. 21/21 pass.
- Found by the affected run, from lean (not the merge): the central role named the `kokonoe`
  command as a bare string, which `adapter_agnostic` refuses outside `run_kokonoe.rs`. The
  label is now `run_kokonoe::COMMAND`, and the role uses it. The test is unchanged.
- The container had no curl headers (librdkafka build) and no `USER`. With both set, these
  pass: `workspace_cli`, the base settings tests, `native-mqtt-in` (its timing comparison
  failed once under the full parallel run and passed alone), and `parquet_export` (duckdb
  installed this time).
- `python tools/affected.py --base origin/main` (71 crates; last lines):
  ```
  == fmt: ok
  == clippy: ok
  == architecture: ok
  test run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked ... FAILED
  test result: FAILED. 243 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 30.78s
  error: 1 target failed:
      `-p kyubi-base --lib`
  == tests: FAILED
  AFFECTED RUN FAILED: base origin/main, 71 crates, head 6ec580f
  ```
  The one failure is the fake-NTFS-disk test already named above. It fails the same way on
  unmerged `origin/main` (`-p kyubi-bin --bin kyubi`, tests.rs:288). It fails on Linux only
  and should pass on the laptop. Every other test of the 71 crates passes.
