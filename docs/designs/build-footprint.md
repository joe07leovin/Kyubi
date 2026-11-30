# Build footprint (hole 59, steps 4 onward)

Status: design, 2026-11-30. Language: Rust workspace settings, Python tools (tools/).
Steps 1-3 of hole 59 (one feature set per check run, the budget and disk floor wired in,
debug info measured) are on `main-work/build-footprint`. This page plans the rest.

The problem in one line: one build folder held 32 GB and 1,112 test executables for 364
programs; seven folders filled the plant machine's disk. The build, not the machine, is the
fault (rules: never blame infra).

## What the repo shows today (static count, origin/main dbfd1d2e5)

| Item | Count | Where it comes from |
|---|---|---|
| Workspace members | 132 (131 libraries) | Cargo.toml `members` |
| Integration test files (`tests/*.rs`, each its own executable) | 293 in 91 crates; 52 crates have more than one | kyubi-bin 27, kyubi-connectors 16, kyubi-ingest-json 13, kyubi-mqtt 11, kyubi-rules-engine 11, kyubi-context 10, kyubi-core 10, kyubi-wal 10, kyubi-sql-sink 9, kyubi-adapter-contract 8, kyubi-gateway 8, kyubi-tui 8, kyubi-command 7 |
| Library unit-test executables | 131, of which 34 libraries have no unit test at all | `src/lib.rs` |
| Program targets | 52 (in 48 crates), plus 17 examples | `src/main.rs`, `src/bin`, `[[bin]]` |
| Test link targets in a full `cargo test --no-run` | about 476 (293 + 131 + 52) | sum of the above |
| build.rs scripts | 14 workspace crates; 11 C builds below (ring, aws-lc-sys, openssl-src, libsqlite3-sys, zstd-sys, cmake users) | `crates/*/build.rs`, Cargo.lock |
| Proc-macro crates | 0 in the workspace, 35 in the lock | Cargo.lock |
| Locked packages | 756; 48 names locked at two or three versions (53 extra copies) | Cargo.lock |
| Debug info | dev: `line-tables-only`; all dependencies: none; sha2 at opt-level 3 | Cargo.toml profiles |
| Linker, rustflags | none set; no `.cargo/config.toml` | |
| Shared compile cache | sccache used when installed (`tools/build_setup.py`), not set up on any host | |

Feature sets asked for the same dependency by different crates (each extra set, built alone,
is another copy of that crate and of everything above it):

- tokio: 42 different feature lists across crates; the workspace entry asks only `macros, rt`.
- reqwest 4, tokio-util 4, futures-util 3, rusqlite 3 (`hooks` in one), tokio-rustls 2
  (`ring` in most, none in native-notify).
- Three crypto providers compiled: ring (tokio-rustls), aws-lc-rs (`aws_lc_rs` in
  kyubi-protocol and native-notify), OpenSSL (native-tls in native-postgres and
  native-sql-in; rdkafka `ssl-vendored` in kyubi-kafka).
- Our own crates' `test-support` feature: on in tests (dev-dependencies), off in program
  builds, so kyubi-config, kyubi-core, kyubi-wal, kyubi-context-contract and their
  dependants are built twice whenever a program build and a test build share a folder.

Heaviest dev-dependencies (crates naming them): tempfile 73, kyubi-core 61, tokio 47,
kyubi-config 36 (brings rusqlite with bundled SQLite C), kyubi-source-process 19, proptest 18,
kyubi-context-contract 15, kyubi-wal 15, kyubi-command-contract 14, kyubi-sink-process 13.

## The design, in order

Each step is one commit that leaves main green; each runs `tools/affected.py` and the step's
own measurement. Steps 1-2 cut the most; 6-7 keep it from coming back.

**1. One integration-test executable per crate.** In each of the 52 crates with several test
files: `tests/main.rs` declares the files as modules (`mod alarms;`), the files move to
`tests/it/`, and `[[test]]` entries collapse to one. Tests keep their names, so filters and
the affected map still work. Integration executables: 293 to 91. Also `test = false` on the 34
libraries without unit tests, and on program targets without them. Test link targets: about
476 to about 240. Doctests are already one executable per crate (edition 2024).
Risk: tests that relied on running in their own process (process-wide state, env vars,
current directory, a global logger, one port). Those are faults (rules: races are faults):
fix them in the crate's own commit, never split them out again. Order: largest first
(kyubi-bin, kyubi-connectors, kyubi-ingest-json), one crate per commit.

**2. One feature set per dependency.** The workspace entry names the full feature union
for tokio, reqwest, tokio-util, futures-util, rusqlite and rustls/tokio-rustls; crates write
`x.workspace = true` and add no features. One crypto provider: ring for rustls everywhere
(aws_lc_rs removed from kyubi-protocol and native-notify). OpenSSL stays only where a
vendor protocol has no rustls path (rdkafka); native-postgres and native-sql-in move to
rustls (tokio-postgres-rustls, tiberius `rustls`). rusqlite leaves kyubi-config (hole 59
step 6): config reads files, a store crate owns SQLite. `test-support` helpers stay, but
program builds and test builds use separate target folders (step 5) so the two feature sets
never evict each other. A check in `tools/affected.py` fails when a crate adds features to a
workspace-pinned dependency. Alternative considered: a generated "workspace-hack" crate
(cargo-hakari). Rejected: one more tool and crate to keep in step; pins are plain TOML.

**3. Dev profile.** Already right: `line-tables-only` for our code, no debug info for
dependencies; the 5% gain from stripping was measured and dropped. Add
`split-debuginfo = "unpacked"` for Linux only via the host settings in step 4 (macOS already
defaults to it; Windows keeps its pdb). Extra `opt-level` per dependency only with a timing
proof like sha2's; no new ones in this design. Routine test builds are dev profile: checked,
`tools/affected.py` has no `--release`. Release builds exist only in packaging
(ci.yml's one program build, release.yml, `tools/package_adapters.py`) and the stress lane's
documented bounds test (`tools/stress/rules.py`); none is on the merge path.

**4. Per-host build settings, not per-machine edits.** A `[hosts]` table in
`tools/build-budget.toml`, selected by `KYUBI_BUILD_HOST` (name only, never a path), read by
`tools/build_setup.py`, which already sets the build environment:
- `linker`: `mold` on Linux when installed (else `lld`, else default); nothing on macOS and
  Windows. Set as `CARGO_TARGET_<triple>_RUSTFLAGS`, so it never lands in a checked-in file.
- `jobs` and `link_threads`: `CARGO_BUILD_JOBS` and the linker's `--threads`. Linux server
  (12 cores, 47 GB): 2 concurrent builds at 6 jobs each, link threads 3. Mini: 1 build,
  jobs = its cores. Laptop: as the mini.
- `concurrent_builds`: the number of build slots (step 5); a third build waits for a slot.
Warning: rustflags are part of every cache key. All builds sharing a folder or a cache must
use identical flags, or everything rebuilds. The host table is the only place they are set.

**5. Warm build folders and a shared compile cache.**
- Linux server: `concurrent_builds` persistent folders (`~/kyubi-target/slot-1`, `slot-2`),
  reused across branches and agents; agents lease a slot (the existing lease in
  `tools/smoke/storage.py`) instead of making and deleting a target per run. `~/.cargo`
  (registry and git) is shared by all. Each slot is bounded by `max_target_gb` and trimmed by
  the idle LRU policy (`tools/trim_build.py` via `tools/trim_target.py`) on the timer from
  steps 1-3; program and test builds use separate profiles' folders inside the slot.
- Mini: one warm folder, keeps its 60 GB free-disk rule (its `floor_gb`).
- sccache on both, each host its own local cache (`SCCACHE_DIR` on the build disk,
  `SCCACHE_CACHE_SIZE` from the host table: server 20 GB, mini 15 GB). Not one cache across
  the two: the mini is arm64 macOS and the server x86_64 Linux, so no entry could be shared.
  Keys are compiler, flags, env and source hashes; absolute paths are part of them, so the
  slots (fixed paths) hit and throwaway worktrees mostly miss: measure the hit rate, keep the
  cache only if it is above 50% on the second build of a branch.
  sccache caches dependencies, not linked executables or incremental workspace crates; set
  `CARGO_INCREMENTAL=0` on build hosts (incremental state was 6.6 GB of loose files).
- File descriptors: sccache's server and the linker hold many files; macOS starts at 256.
  Set `LimitNOFILE=65536` in the server's systemd unit and `SoftResourceLimits` in the mini's
  launchd job; `tools/build_setup.py` refuses to start a build below 8192.

**6. Collapse duplicate versions (53 extra copies).** Ours to fix: crossterm 0.28 in
kyubi-base, kyubi-collector, kyubi-tui (ratatui uses 0.29); `rand = "0.8"` in the workspace
(used by kyubi-connectors; everything else is on 0.10); base64 0.22 in seven crates
(reqwest and parquet use 0.23). Check whether termwiz is built at all
(`cargo tree -i termwiz -e features`): it alone brings thiserror 1, nix 0.29, fancy-regex 0.11,
syn 1 and sha2 0.10; drop the ratatui feature that pulls it. Not ours: the RustCrypto 0.10
line (rsa 0.9, sha2 0.10, hmac 0.12, x509-cert 0.2) comes from async-opcua, which we never
modify (MPL exception); rustls-webpki 0.102 from rumqttc 0.25; windows-sys 0.52 from ring;
these wait for upstream. Then deny.toml `multiple-versions` stays `warn` with a count guard in
step 7, so the number can only go down.

**7. Baseline, target and guard.** `tools/build_footprint.py` (new, Python) records to
`tools/build-footprint.json` per host: clean build time, peak RAM, target folder size, test
link targets, duplicate-version count, distinct feature sets of pinned dependencies.
It runs nightly, not per merge. Its static part (counts from Cargo.toml and Cargo.lock, no
compile, under a second) runs in `tools/affected.py` on every check and fails when test link
targets, duplicate versions or feature sets go above the recorded number. Lowering the
number is part of the commit that earns it.

| Measure | Baseline | Target |
|---|---|---|
| Test link targets | ~476 | ~240 |
| Integration-test executables | 293 | 91 |
| Duplicate locked versions | 53 | under 25 (rest upstream) |
| Crypto providers | 3 | 1 (+ OpenSSL for rdkafka only) |
| tokio feature sets | 42 | 1 |
| Target folder after full test build | 27-32 GB | under 8 GB (`max_target_gb`) |
| Clean build time, peak RAM | first nightly run records them | measured, not guessed |

## Blast radius

Step 1 touches every crate's tests (moves, no logic changes); merge conflicts with lanes
editing tests: do one crate per commit, smallest-conflict first. Step 2 changes which TLS
code runs in the PostgreSQL, SQL Server and notify adapters: their TLS tests must pass on
Windows, Linux and macOS before merge. Steps 3-5 change only build hosts and tools; plants
and installers are untouched. Step 6 bumps dependencies: read their change logs; crossterm
touches the terminal screens.

## Not covered

Release build size and time (release.yml), the web build (npm), Docker images, CI minutes
(hole 27), a remote shared cache across hosts, splitting kyubi-bin's 27 test files by
behaviour (they become modules, not fewer tests), compile time of our own code (a separate
measure once the copies are gone), and whether the 52 programs should be fewer.
