# R3: one shared package runtime
Status: BRIEF (reviewer for the owner 2026-11-22: tasks/known-holes.md "Refactoring" R3, holes 9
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
