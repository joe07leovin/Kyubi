# R3: one shared package runtime
Status: BUILT (17 of 23 packages on the shared runtime; 6 kept, see Result). Was BRIEF (reviewer for the owner 2026-11-22: tasks/known-holes.md "Refactoring" R3, holes 9
and 19; plan shown before any code)

Branch: main-work/refactor-r3, from origin/main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/refactor-r3.md on branch main-work/refactor-r3, then build it.`

## Why
Every package copies its own start-up: reading `--package-manifest`, building its runtime,
loading its policy, mapping the outcome to an exit code and a fixed line. A fix to one copy
(a withheld detail, a thread count, an exit line) has to be made 22 times, and a new package
starts by copying the nearest one.

## Measured (origin/main 4bfab1c7)
| Copied in package crates | Crates |
|---|---|
| `--package-manifest` parsing (artifact, digest, length) | 22 |
| own tokio runtime builder in main | 22 |
| own exit code and stop line | 25 |
| `policy()` wrapper over its documents | 17 |
| reads its own stdin | 16 |
| own reconnect wait: kyubi-retry `Backoff` | 3 (native-mqtt-in, kyubi-mqtt, kyubi-sparkplug-write) |
| own reconnect wait: hand-written | 2 (kyubi-kafka, kyubi-iec104) |
Already shared, per package family: kyubi-plant-source `serve`, kyubi-push-source `serve`,
kyubi-sql-sink `run_cli`/`serve`, kyubi-write-process `serve_driver`/`serve_intake`, and the
source and sink process servers. Holes 9 and 19 (restart and delivery waits) are fixed on the
host side; this lane does not change them.

## Target
1. One crate (`kyubi-package`, neutral) owns a package's life outside its protocol:
   `kyubi_package::main(Package)` reads `--package-manifest` and prints the manifest, builds
   the runtime with the policy's thread count, runs the package's `serve`, and maps the outcome
   to the exit code and the package's own fixed stop line (each package keeps its words; detail
   stays withheld where it is today).
2. A package declares itself as data: name, stop line, manifest function, policy, serve. Its
   `main.rs` is that declaration and one call.
3. Reconnect waits use kyubi-retry `Backoff` with the waits each package has today (the two
   hand-written ones keep their numbers, written as a `Backoff`).

## Steps (one commit each, `python3 tools/affected.py` once at BUILT; no behaviour change)
1. This brief (owner sees it first).
2. Architecture test: a package's `main.rs` builds no runtime and parses no
   `--package-manifest` itself; the packages that still do are listed and may only shrink.
3. The `kyubi-package` crate with `main(Package)`, tested with a fake package (manifest
   printed byte for byte, exit codes, stop line, thread count from the policy).
4. Packages move one family per commit: plant sources (native-bacnet, dnp3, melsec-mc,
   mtconnect, http-in, telegraf-in, webhook), push sources, sinks (sql profiles, http, kafka,
   mqtt), write packages, names packages, templates, the rest. Each list entry leaves in the
   same commit.
5. Reconnect waits: kyubi-kafka and kyubi-iec104 onto `Backoff`, same waits.
6. Lock: the list empty.

## Proof
- Each package's manifest output is byte for byte the same before and after (a test runs
  `--package-manifest` for every package and compares with the bytes from main).
- Exit codes and stop lines unchanged (the conformance kits and smoke cases).
- All tests pass, edited only for import paths.

## What breaks (each a named test in Result)
- A package whose policy cannot be read stops with its own stop line and code 1, as today.
- A `--package-manifest` with the wrong number of arguments is refused as today.

## Not in this lane
The host side (supervision, restart budget, delivery waits: holes 9 and 19, fixed); the
protocol code of any package; R6 (commands).

## Result
| Step | Commit | What |
|---|---|---|
| 2 rule | 4bcc7251 | `packages_start_through_the_shared_runtime`: OWN_START_UP (23) may only shrink |
| 3 runtime | e9d7d1b5 | kyubi-package `main(Package)`: manifest flag, runtime (one thread, several, or the policy's count), serve, exit code and the package's stop line (withheld, or the cause after a prefix); 5 tests with a fake package |
| 4 packages | 0ac13bed, 3503b4bb, 7801f095 | 17 packages move: 8 plant sources and templates, fins, iec104, kafka, notify, 3 write/intake packages, influxdb, sqlserver; each `main.rs` is its declaration (13-25 lines) |
| words kept | this commit | the refusal of wrong manifest arguments keeps "Expected artifact, fingerprint and length" (shown by the packages that say their cause) |
| 5 waits | not changed | kyubi-kafka (pause while its local queue is full) and kyubi-iec104 (fixed reconnect delay) are constant waits, not retry schedules; a `Backoff` with no growth and no jitter would change nothing |
| left (6) | listed | kyubi-mqtt, native-mqtt-in, native-http-json, native-sql-in, template-business (tools with several modes, `--check`, `--simulate`, `--collect`, `record`, sharing one runtime synchronously), sealed-link (no async runtime). They need a modes hook in the runtime; owner to decide whether that is worth it |
| tests | | moved packages 154 passed, 0 failed; kyubi-package 5; architecture 35; runtime_documents (runs `--package-manifest`) ok |
| affected (base origin/main, 91 crates, head 4b189a2c) | | fmt, clippy, architecture ok; 2,587 passed, 1 failed: the storage refusal |
| decision | | the 6 left stay listed (OWN_START_UP, may only shrink): their start-up is not the shared one (kyubi-mqtt takes `--format` before the manifest flag; native-mqtt-in reads its policy before the manifest; native-sql-in checks a profile with no runtime; native-http-json and template-business run several modes on one runtime; sealed-link has no async runtime). A hook for them would be a free-form `main`; safer to leave them (builder's choice, for the reviewer) |
| main merged | | origin/main 7ef72250 into R3; its 3 new packages (kyubi-command-inbox, native-modbus-write, native-write-suggest) start through the shared runtime too |
| write contract (reviewer) | | WriteDriver, NativeWrite, NativeStatus, NotSentReason, WriteOutcome, WriteTimeout move unchanged from kyubi-command (ports.rs) to kyubi-command-contract (`write`); no forwarding re-export. kyubi-opcua-write, native-modbus-write, kyubi-sparkplug-write and kyubi-write-process drop kyubi-command; the write packages speak the command contract (SPOKEN_CONTRACTS gains sparkplug-write and modbus-write beside opcua-write); installed packages may use the command contract, not the runtime |
| rule | | `adapters_and_infrastructure_depend_on_no_feature_crate` counts kyubi-command as a feature (checked: fails when native-modbus-write depends on it again) |
| tests | | command, contract, gateway, the write and intake packages: 117 passed; architecture 35; runtime_documents ok |
| affected (base origin/main, 94 crates, head df90b2d3) | | fmt, clippy, architecture ok; 2,615 passed, 1 failed: the storage refusal |
| main merged again | | origin/main afa846c3: its new native-clamav-scan (a one-shot scanner) starts through the shared runtime's new blocking entry (`main_blocking`: manifest flag, serve in place, stop line; a cause with no words says nothing, so a closed output still fails silently); the list stays at 6 |
| affected (base origin/main, 110 crates, head 95e563d1) | | main merged; its new native-http-json-write moves onto the shared runtime and the write contract; fmt, clippy, architecture ok; 2,842 passed, 1 failed: the storage refusal |
