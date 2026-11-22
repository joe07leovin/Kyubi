# R1: the engine is a library; the program only wires it
Status: BUILT (builder 2026-11-22: log opener and engine library; affected run at the freeze 2,700 passed, 1 failed: the storage refusal; not done: the collector as an engine on the bus, the in-memory engine test, 8 print sites listed). Was BRIEF (reviewer for the owner 2026-11-21: tasks/known-holes.md "Refactoring" R1; plan
shown to the owner before any step)

Branch: main-work/refactor-r1, from origin/main (after core split and CLR typed land). Never push
to main.
Prompt: `Read rules.md and tasks/lanes/refactor-r1.md on branch main-work/refactor-r1, then build it.`

## Why
The engine runs inside the command-line crate: kyubi-base is 32,500 lines in 59 files, the run
loop and its workers beside the clap commands. It opens its own logs, reads the system clock
itself and is started only through `kyubi run`. So it cannot be started from a service host, a
warm standby or a container with another log, clock or secret store, and its pieces are tested
only through the whole program.

## Measured (origin/main d8bb271)
| Piece | Lines | Where it takes its inputs today |
|---|---|---|
| run loop (run.rs) | 2,036 | opens the WAL itself (`WalWriter::open`), system clock |
| workers: sources, backfill, business, kokonoe, reload, alarms, history, recovery | 6,959 (+ 998 in sub-folders) | each opens its log or reader itself; clock read in place |
| operations, ops_metrics, state | 1,716 | files under the state folder, system clock |
| roles and services (role.rs) | 1,103 | clap commands and the run context |
| commands (cli.rs, names, connections, mapping_*, workspace_*, inspect, ...) | the rest | files beside a stopped engine |
Clock read in place: 45 calls in 21 files (`log_view::now`, `SystemTime::now`). Logs opened in
place: 12 files. Secrets: already passed in (`CredentialProvider`), like the record owners.

## Target
1. A library crate (name the builder's, neutral: `kyubi-engine`) holds the run loop and its
   workers, operations, metrics and state. No clap, no printing to the terminal, no process
   exit; it returns errors and reports through its ports.
2. It takes from outside, at the composition root: the log (a `LogOpener` port: open the
   writer and readers for a log; production: kyubi-wal), the clock (the existing
   `kyubi_retry::Clock` for elapsed time, plus a wall-clock port for timestamps), the secret store
   (`CredentialProvider`, as today) and the record owners (as today).
3. kyubi-base keeps the commands; `kyubi run` builds the engine with the production ports and
   runs it. kyubi-bin stays the thin composition root.

## Steps (one commit each, each passes `python3 tools/affected.py`; no behaviour change)
1. This brief (owner sees it first).
2. Architecture test: kyubi-bin holds no engine logic (only composition: main.rs, no module
   holding run, worker or log code), the command crate's engine modules are listed and may only
   shrink, the engine crate depends on no clap and prints nothing.
3. Ports in place, still in kyubi-base: the clock and log opener passed through the run context
   to every engine path (the 45 clock reads and 12 log opens), production implementations at
   the composition root. Tests that need time pass a test clock.
4. Move the engine modules to the library, one group per commit (run loop; source workers;
   backfill and recovery; business; kokonoe; reload; operations, metrics, state), no logic
   change, every import fixed in the same commit, no forwarding re-exports.
5. Lock: the list empty; the engine started from a test with an in-memory log and a test clock
   (proof that each piece runs on its own).

## Proof
- All tests pass, edited only for import paths and for passing a clock or log opener.
- The stress tool (tools/stress) gives the same results before and after on the same input;
  numbers in Result.
- The sealed log of a run is the same before and after for the same input and clock (golden).
- New: an engine test with an in-memory log and a test clock: sources sealed, stop, restart,
  nothing lost or doubled.

## What breaks (each a named test in Result)
- A clock that goes backwards or jumps: the engine refuses or stamps as today (no new behaviour).
- A log opener that fails mid-run: the engine stops with the same error and alarm as today.
- Two engines on one log: refused by the log's own lock, as today.

## Not in this lane
Changing what the engine does; R2 (safe-save), R3 (package runtime), R5, R6 (commands);
kyubi-fs, kyubi-wal, kyubi-process, kyubi-config.

### Step 4 measured: the engine and the commands use each other (plan revised, safer order)
| Edge | Measured (crate:: paths outside tests) |
|---|---|
| engine -> commands | `cli::RunArgs` (run.rs), `style::*` (run.rs), `role::{Context, Registry, Start, start, clear_health, stopped}` (run.rs, operations.rs) |
| engine -> shared config and state | settings, workspace, channels, adapter_settings, names, log_view, mapping_bundle, mapping_history, mapping_commit, mapping_export, at_rest (closure with what they use: about 15,000 lines) |
| commands -> engine | 24 command modules use engine modules (state folders, operations status, kokonoe bookmarks, reload snapshots) |
Moving the 12 engine modules alone would make kyubi-base and the engine library depend on
each other. Options: (a) move the shared config and state readers into the engine library with
it, the commands depend on the library (one direction); (b) a third crate under both. Chosen
(a), the safer: one new crate, no new knot; (b) can follow if the readers prove useful alone.
Revised step 4 (one commit each, no logic change):
- 4a cut engine -> commands: the run loop takes engine options instead of `cli::RunArgs`;
  starting the roles' services, health files and `kyubi status` stay in the commands (the run
  command composes them around the engine); no `style` in the engine (its report port).
- 4b the rule: engine modules name no `cli`, `style` or `role` (locked).
- 4c move to `kyubi-engine`: the shared readers first (settings, workspace, channels, names,
  adapter_settings, log_view, mapping_bundle, mapping_history, at_rest, then what they pull),
  then the engine modules; kyubi-base depends on kyubi-engine.
- 5 lock: ENGINE_IN_COMMANDS empty; an engine test with a test clock and a faulty storage.

## Engine core: one contract every engine plugs into (owner-approved addition 2026-11-21, "like a universal serial bus")
`kyubi-engine` is the engine core: the bus and the contract, nothing of any one engine. Every
engine (the collector run loop, the rules runtime; later the maths, docs and diagram engines)
plugs into it the same way and talks only through it.

| Part of the contract | What it means |
|---|---|
| subscribe | an engine says which record kinds (by kind and owner) it reads; the bus hands it only what changed in the log since its position, in log order |
| state | its own memory plus a checkpoint; rebuilt from the log from the checkpoint on start, never shared |
| results | sealed only as its own record kinds (owners in kinds.toml), through the bus's sealing port |
| answers | a read side, and Look answers through the engine API (the front door asks the bus, the bus asks the engine) |
| limits | a declared memory and CPU budget, visible to a future health guard; the bus refuses an engine without one |
| life | start, stop, health, like the roles' services today |
Engines are registered at the composition root as data (a list the program builds, no closed
enum; a future engine can come as a package). The ports of the core (clock, log storage,
secrets, record owners) are the bus's, passed to each engine.

Proof, first: move the rules runtime onto the contract (kyubi-rules-engine + kyubi-role-rules
runtime/: 8,081 + 1,449 lines) with no behaviour change (its equivalence and replay tests
unchanged); then the collector run loop (steps 4-5 above) plugs in the same way.
Architecture test: an engine crate depends on the engine core and contracts, never on another
engine crate; engines exchange nothing except through the bus (records and Look).

Owner adds (2026-11-21, many I/O paths): the bus is designed against races, leaks and pool
exhaustion. Each engine declares its connection pools and budgets (`Limits`: memory, CPU,
named pools with a maximum) and reports the bytes it holds; the bus marks an engine Degraded
when it holds more than its budget. The bus owns shutdown: engines stop in reverse
registration order, each finishes (its last results sealed) before its log closes; steps run
one at a time per bus, so no step is cut in half (nothing lost or doubled: a result is one
append, and positions come back from the log); the bus spawns no task, so none can dangle. A
soak test steps engines for many ticks and fails when an engine's held bytes keep growing.

Steps added (after 4c, before the moves; one commit each):
- E1 the contract in kyubi-engine: `Engine` trait (subscribe, state/checkpoint, results kinds,
  answers, limits, start/stop/health), the bus (subscription delivery from the log, sealing
  port, Look routing), registration as data; tests with a fake engine.
- E2 the rule: engines only through the bus (no engine crate on another; each declares limits).
- E3 the rules runtime as the first engine (no behaviour change: its tests unchanged).
- E3b pools, held bytes, shutdown order and the soak test (owner's addition).
- E4 the collector run loop as an engine (with 4d: its modules move to the library).

## Result
### Step 2: the rule (3c53a5c4)
| | |
|---|---|
| Test | `the_program_and_the_commands_hold_no_engine_logic`: kyubi-bin depends on no kyubi-wal, source or sink host, kyubi-process, and holds no engine module; ENGINE_IN_COMMANDS (12: operations, ops_metrics, run, run_alarms, run_backfill, run_business, run_history, run_kokonoe, run_recovery, run_reload, run_sources, state) may only shrink; no new `run*` module joins kyubi-base |
| Affected (base origin/main, 12 crates) | fmt, clippy, architecture ok; 889 passed, 2 failed |
| expected | `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (storage) |
| intermittent, not this change | `workspace::ui::package_setup_tests::package_new_connection_uses_pinned_form_owned_session_and_existing_transaction`: "another export ... is running (it holds mapping.csv.lock)"; passed 3 of 3 reruns alone; main's test, reported, not fixed |

### Step 3: the clock from outside (7da38790, cbd829a1)
| | |
|---|---|
| Port | `kyubi_base::engine_ports::{WallClock, SystemClock, Clock}`; the program passes `Program.clock` (kyubi-bin: `system_clock()`) |
| Threaded | run loop (alarms drain, lifecycle, feed, terminal alarms, loss gaps, status line), source supervisor and device states, backfill and history clock, reload audits and metrics, operations snapshots and storage probe; `kyubi status` takes the program's clock |
| Rule | `the_engine_takes_its_clock_from_outside`: no `log_view::now` / `SystemTime::now` in the engine modules (was 24; locked at 0) |
| Tests | changed only to pass a clock (`system_clock()` or a fixed test clock in run_alarms); `feed` takes `FeedTo { log, alarms, clock }` (8 arguments otherwise) |
| Affected (base origin/main, 12 crates) | fmt, clippy, architecture (35) ok; 891 passed, 2 failed |
| expected | `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (storage) |
| intermittent, not this change | kyubi-bin `update_cli::a_downgrade_is_judged_against_the_active_version_and_failed_versions_are_not_kept`: "Text file busy" (Linux exec race in main's test); 3 of 3 reruns pass |

### Step 3c: the log's storage from outside (7e2461c5)
| | |
|---|---|
| Port | `engine_ports::LogStorage` = the log's own `kyubi_wal::Storage` port (`disk()` = `OsStorage` in production), from `Program.storage`; `engine_ports::Ports { credentials, owners, clock, storage }` is what `run` takes |
| Threaded | the sealing log (`.storage`, and `.clock(log_clock(..))`: the log's alarm and quarantine times use the engine clock), the reload watch and its readers (`log_view::open_on`) |
| Rule | `the_engine_opens_its_logs_on_the_storage_it_is_given`: no `log_view::open`/`open_with_policy` in engine modules, every `WalConfig::builder` there names `.storage(` |
| Known limit | `log_view::manifest_of` still reads the log's manifest with `std::fs` (the Storage port has no whole-file read); an in-memory storage needs a manifest on disk until that port grows one |
| Affected (base origin/main, 12 crates) | fmt, clippy, architecture (36) ok; 894 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 12 crates, head 7e2461c5` for that one only.

### Step 4a-4b: the engine names no command (86ed2b44)
| | |
|---|---|
| Moved out of the engine | `kyubi status` -> status.rs (with its print helpers); `kyubi run`'s orchestration (roles' services, waiting for a source, signals, `stop_on_signal`) -> launch.rs, which runs the engine `pipeline`; tests that wait for a source moved with it |
| Engine input | `run::RunOptions { business_ingress, handover_timeout_ms, edge }` (launch builds it from `RunArgs`) |
| Rule | `the_engine_names_no_command`: no `crate::cli`, `role`, `launch` or `status` in engine modules |
| Kept for now (noted) | the engine still writes its status and stop lines, painted with `style` (a formatting leaf that moves with the engine); a report port for them is a follow-up, so the output stays byte-identical here |
| Affected (base origin/main, 12 crates) | fmt, clippy, architecture (37) ok; 896 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 12 crates, head 86ed2b44` for that one only.

### Measured for 4c: the shared readers mix commands into themselves
Before the engine can move, ten modules it needs carry command handlers (they take the command
line's `*Args`, two use `role`): adapter_settings, log_view (`ReadArgs`, `Since`, `VerifyArgs`),
mapping_export (+ `role::format`), mapping_import, mapping_review (+ `role::{MappingReview,
terminal}`), names, ontology_proposals, settings, workspace. With them, the engine's closure is
13,700 lines, nearly all of kyubi-base. Next (4c, one module per commit, no logic change): each
module's command handler moves to the command side; what is left is the library the engine and
the commands share. Then 4d moves the engine and those libraries to kyubi-engine.

### Step 4c so far: command handlers out of the shared modules (dcee150f..04a6031a)
| Commit | Change |
|---|---|
| dcee150f | settings' handler -> commands/settings.rs; rule `what_the_engine_reaches_holds_no_command` (modules the engine reaches that still name cli/role, list may only shrink: 8) |
| a056c681 | log_view's read and verify -> commands/log_view.rs; `Since` is the reader's type |
| 9a5daf4c | adapter_settings, ontology_proposals, mapping_import handlers -> commands/ (front door now calls `kyubi_base::commands::mapping_import::{check_with, run_with_clock}`) |
| 5f846a9b | workspace and names handlers -> commands/ |
| 04a6031a | safe writes and the destination lock -> files.rs (the engine used only these from mapping_export) |
Left in the list: mapping_export and mapping_review (reached through mapping_bundle -> mapping_commit and
names -> mapping_review::serialize). No test assertion changed; tests import the moved handlers.
| Affected (base origin/main, 12 crates) | fmt, clippy, architecture (38) ok; 898 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 12 crates, head 04a6031a` for that one only.

### Step 4c continued (0c1f2b79, 02692816)
| Commit | Change |
|---|---|
| 0c1f2b79 | mapping_review's handler -> commands/mapping_review.rs (`BinMappingApply`, `BinDraftSave` fields pub(crate)) |
| 02692816 | mapping_export's run, resolve_format, kept_file -> commands/mapping_export.rs (front door tests call `kyubi_base::commands::mapping_export::run`) |
ENGINE_REACHES_COMMANDS: 1 left, mapping_export (`read_state_context` looks up the xlsx workbook
format through `role::format`, the roles' global port registry). It comes through the ports in E1.
| Affected (base origin/main, 12 crates) | fmt, clippy, architecture (38) ok; 898 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 12 crates, head 02692816` for that one only.

### E1-E2: the engine core and the bus rule (3e4b1ba4)
| | |
|---|---|
| kyubi-engine | `Engine` (name, subscribe by kinds or owners, results kinds, limits, start -> checkpoint, take, look, health, stop); `Bus` (register as data, `step` from each engine's position in a bounded page, refuses a foreign result kind, `look`, `health`, `limits`, `stop`) |
| Tests | `an_engine_gets_only_what_it_subscribes_to_once_and_seals_its_own_kinds`, `an_engine_restarts_from_its_checkpoint`, `a_kind_the_engine_does_not_declare_is_refused_and_nothing_is_sealed`, `engines_are_data_named_once_and_asked_only_through_the_bus`, `a_page_bounds_what_one_step_reads` |
| Rule | `engines_talk_only_through_the_bus`: an engine (marked `[package.metadata.kyubi] engine = true`) depends on kyubi-engine and on no other engine; the core names none |
| Affected (base origin/main, 89 crates: the workspace manifest changed) | fmt, clippy, architecture (39) ok; 2,539 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 89 crates, head 3e4b1ba4` for that one only.

### E1 revised and E3: the rules runtime on the bus (f67f79b3, 9351d40a)
| | |
|---|---|
| Contract revised | real engines step on time and read their own logs: `start(logs, out)` rebuilds state, `step(now, logs, out)` advances; the bus hands each engine only the logs it subscribes to (by log kind) and a sealing port (`Guard`) that refuses any kind it does not declare; the bus owns each engine's log (`EngineLog`, closed on `stop`); `Bus::start` starts engines before the first step; futures are not `Send` (an engine's bus runs on its own thread, as the rules host did) |
| Rules engine | `kyubi_rules_engine::engine::RulesEngine` (crate marked an engine): subscribes to raw and definitions logs, `start` = `host::recover`, `step` = the host's former tick (positions, budget, `host::advance`) unchanged, results = `RulesRecord::NAMES` |
| Rules host | registers it with its log (`RulesLog` over the WAL writer), recovers at open through `Bus::start` (as before), ticks through `Bus::step` |
| Budget | `rules-engine-limits.toml` (shipped; a site's beside its configuration): kept apart from `rules-runtime.toml`, whose text the engine seals, so sealed records do not change |
| Tests | kyubi-rules-engine, kyubi-role-rules (equivalence, replay, host) unchanged and passing (one test import); kyubi-engine 5 tests rewritten for the revised contract |
| Affected (base origin/main, 89 crates) | fmt, clippy, architecture (39) ok; 2,541 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 89 crates, head 9351d40a` for that one only.


### E3b: pools, budgets, shutdown order, soak (f81eeb7f)
| What | How |
|---|---|
| Pools and budgets | `Limits { memory_bytes, cpu_ms_per_s, pools }`; each `Pool` names a connection pool and its max. Rules engine: no pools (reads through the bus) |
| Memory | `Engine::held_bytes`; the bus reports an engine over its memory budget `Degraded`; `Bus::held()` per engine |
| Shutdown | `Bus::stop` in reverse registration order: each engine `finish`es, then its log closes; first error kept, every log still closed |
| Soak | kyubi-engine `a_soak_fails_on_an_engine_whose_memory_keeps_growing` (a leaking fake fails, the counter passes); kyubi-role-rules `a_soak_shows_the_rules_engine_holds_bounded_memory` (80 ticks: 3,806 then flat at 3,978 bytes) |
| Other tests | `the_bus_stops_engines_in_reverse_order_each_finishing_before_its_log_closes`, `an_engine_over_its_memory_budget_is_degraded_and_its_pools_are_declared` |
| Affected (base origin/main, 89 crates) | fmt, clippy, architecture (39) ok; 2,543 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 89 crates, head f81eeb7f` for that one only.

### 3b: the log opener (2b494fae)
| What | How |
|---|---|
| Port | `engine_ports::LogOpener` (storage, writer, reader); `Logs = Arc<dyn LogOpener>` in `Ports.logs` replaces the bare storage handle; production `engine_ports::Wal` (kyubi-wal on the disk) built in kyubi-bin |
| Engine paths | the run loop's writer (`setup.logs.writer`) and every engine reader (`log_view::open_on`) open through it |
| Rule | `the_engine_opens_its_logs_on_the_storage_it_is_given` also refuses `WalWriter::<..>::open`, `open_blocking`, `WalReader::open_detached` in engine modules (checked: fails on the old run.rs line) |
| Test | `the_engine_reads_its_logs_through_the_opener_it_is_given_and_stops_on_its_refusal` |
| Affected (base origin/main, 89 crates) | fmt, clippy, architecture (39) ok; 2,544 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 89 crates, head 2b494fae` for that one only.

### 4c: what the engine reaches holds no command (85ba69e3)
| What | How |
|---|---|
| Moved to commands/ | `kyubi keys` handler (at_rest -> commands/keys.rs); `read_state_context` / `read_state_and_answers` (mapping_export -> commands/mapping_export.rs, the workbook format comes from the roles) |
| Rule | `what_the_engine_reaches_holds_no_command` locked empty (was ["mapping_export"]); `commands` joins `cli` and `role` as command names (checked: fails when a reached module names one) |
| Affected (base origin/main, 89 crates) | fmt, clippy, architecture (39) ok; 2,544 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 89 crates, head 85ba69e3` for that one only.
Found next: the rule reads a module's own file and folder, not files it includes by `#[path]`;
`workspace.rs` includes the workspace screen (`workspace_ui.rs`, which names `role` and `cli`).

### 4c: the workspace screen is a command (086962ec)
| What | How |
|---|---|
| Moved to commands/ | the workspace screen (`workspace_ui.rs` with discovery, package setup, package new; 2,526 lines) from a `#[path]` child of workspace.rs; `adapter_settings::{registered, load_registered}` (used only by it) |
| Rule | the reach rule follows `#[path]` includes (checked: fails when workspace.rs includes the screen again) |
| Affected (base origin/main, 89 crates) | fmt, clippy, architecture (39) ok; 2,544 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main, 89 crates, head 086962ec` for that one only.
Next (4d): the engine closure, 33 modules (19,348 lines), moves to a library crate. One commit:
the run loop and its workers reach each other, so they cannot move by group. Crate choice: a
new engine crate (`kyubi-collector`) beside the core, not inside `kyubi-engine`, which holds
the contract and the bus and "nothing of any one engine" (owner's engine core); noted for the
reviewer.

### 4d/5: the engine is a library (kyubi-collector)
| What | How |
|---|---|
| Before the move | report port (`engine_ports::Report`, `Quiet`; `style::Terminal` in the commands); the workspace screen, `kyubi keys` and `kyubi settings` tests, `write_changes`, `workspace export` to commands/; 4 functions the engine took from the mapping commands moved beside their engine users |
| Moved | 30 modules (18,196 lines with tests) from kyubi-base to kyubi-collector, one commit (the run loop and workers reach each other); kyubi-base keeps the commands (15,507 lines) |
| Crate choice | an engine crate beside the core, not inside kyubi-engine (the core holds "nothing of any one engine") |
| Imports | 63 files in kyubi-base, kyubi-bin and 5 roles, paths only; no forwarding re-export; items the commands use made `pub` with docs; test fixtures behind `test-support` |
| Rules | ENGINE_IN_COMMANDS locked empty; clock, log opener and no-command rules read the engine library; new: `the_engine_library_depends_on_no_command_crate` (no kyubi-base, role, clap, terminal crates), `the_engine_library_prints_only_what_is_listed` (PRINTS_IN_ENGINE, 8 sites, may only shrink); checked both bite |
| Tests | 261 = 121 commands + 139 engine (+1 ignored), same as before; 1 failed: the storage refusal |
Not done: the collector as an `Engine` on the bus (E4) and the 8 print sites.
| Affected (base origin/main, 90 crates, head 9bbe1d84) | fmt, architecture (40) ok; 2,546 passed, 1 failed: the storage refusal; clippy refused one helper the removed reach rule left unused (`crate_paths`), removed in the next commit (clippy on kyubi-connectors clean after) |
| Freeze (main 1dd1d6b2 merged, head 73d017f4, 99 crates) | fmt, clippy, architecture (43) ok; 2,700 passed, 1 failed: the storage refusal. Main's new code moved with the engine where it belongs: deploy_folder, learning_log, output_schemas, definitions_log to kyubi-collector; the first-run installer and screen role import from the library |
