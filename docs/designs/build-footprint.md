# Build footprint (hole 59, steps 4 onward)

Status: built on `main-work/build-speed`, 2026-12-01 (steps 1 to 7, one commit each). Language:
Rust workspace settings, Python tools (tools/). Steps 1-3 of hole 59 (one feature set per check
run, the budget and disk floor wired in, debug info measured) are on `main-work/build-footprint`;
this page designed the rest and the branch above built it. What was built, what was measured and
where the build differs from this page is in "As built" at the end.

The problem in one line: one build folder held 32 GB and 1,112 test executables for 364
programs; seven folders filled the plant machine's disk. The build, not the machine, is the
fault (rules: never blame infra).

## What the repo shows today (static count, origin/main dbfd1d2e5)

| Item | Count | Where it comes from |
|---|---|---|
| Workspace members | 132 (131 libraries) | Cargo.toml `members` |
| Integration test files (`tests/*.rs`, each its own executable) | 292 in 91 workspace crates; 52 crates have more than one (`connectors/java-plc4x/tests/host.rs` is not a workspace member) | kyubi-bin 27, kyubi-connectors 16, kyubi-ingest-json 13, kyubi-mqtt 11, kyubi-rules-engine 11, kyubi-context 10, kyubi-core 10, kyubi-wal 10, kyubi-sql-sink 9, kyubi-adapter-contract 8, kyubi-gateway 8, kyubi-tui 8, kyubi-command 7 |
| Library unit-test executables | 131, of which 34 libraries have no unit test at all | `src/lib.rs` |
| Program targets | 52 (in 48 crates), plus 17 examples | `src/main.rs`, `src/bin`, `[[bin]]` |
| Test link targets in a full `cargo test --no-run` | about 475 (292 + 131 + 52) | sum of the above |
| build.rs scripts | 14 workspace crates; 11 C builds below (ring, aws-lc-sys, openssl-src, libsqlite3-sys, zstd-sys, cmake users) | `crates/*/build.rs`, Cargo.lock |
| Proc-macro crates | 0 in the workspace, 35 in the lock | Cargo.lock |
| Locked packages | 756; 48 names locked at two or three versions (53 extra copies). An upper bound only: the lock also holds packages never built (termwiz, quinn) | Cargo.lock |
| Debug info | dev: `line-tables-only`; all dependencies: none; sha2 at opt-level 3 | Cargo.toml profiles |
| Linker, rustflags | none set; no `.cargo/config.toml` | |
| Shared compile cache | sccache used when installed (`tools/build_setup.py`), not set up on any host | |

Feature sets asked for the same dependency by different crates (each extra set, built alone,
is another copy of that crate and of everything above it):

- tokio: 42 different feature lists across crates; the workspace entry asks only `macros, rt`.
- reqwest 4, tokio-util 4, futures-util 3, rusqlite 3 (`hooks` in one), tokio-rustls 2
  (`ring` in most, none in native-notify).
- Three crypto providers compiled: ring (workspace tokio-rustls, Cargo.toml:109);
  aws-lc-rs from four routes: `aws_lc_rs` on rustls in kyubi-protocol and native-notify;
  reqwest 0.13's `rustls` feature (workspace pin Cargo.toml:142, and the own pins in
  kyubi-http-common, kyubi-http-sink, native-influxdb, native-notify, native-webhook), which
  turns on `__rustls-aws-lc-rs` and so hyper-rustls `aws-lc-rs` and rustls-webpki's
  aws-lc-rs; tiberius 0.13 `rustls` (native-sqlserver, native-sql-in), which takes
  tokio-rustls with default features, and those include `aws_lc_rs`. OpenSSL: native-tls in
  native-postgres and native-sql-in (system OpenSSL on Linux; SChannel and Security.framework
  on Windows and macOS); rdkafka `ssl-vendored` in kyubi-kafka builds OpenSSL from source.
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
`tests/it/`, and `[[test]]` entries collapse to one. Test functions keep their names, now
under a module path (`alarms::x`). Integration executables: 292 to 93. Also `test = false` on
the 34 libraries without unit tests, and on program targets without them. Test link targets:
about 475 to about 242. Doctests are already one executable per crate (edition 2024).

One exception, by rule not by list: a `[[test]]` with `harness = false` is a program that
tests start, not a test file, and stays its own target. Callers find it by its target name:
`kyubi_lease::testing::test_program(package, target)` (src/testing.rs:257) builds
`cargo test -p <package> --test <target>` and keeps the artifact whose `target.name` equals
it; the gateway tests (business_write.rs:51, commission_walk.rs:68, configuration_input.rs:25,
lease_walk.rs:125, write_path.rs:67) and kyubi-lease tests/package.rs:25 pass the names as
literals; kyubi-sandbox `child` (child.rs:49) and kyubi-write-process `pipe` (pipe.rs:170,
:497) start themselves through `current_exe()`. Today there are four: kyubi-gateway
`fixture_package`, kyubi-lease `witness_fixture`, kyubi-sandbox `child`, kyubi-write-process
`pipe`. The first two sit in crates that collapse, so kyubi-gateway and kyubi-lease keep two
integration executables each (`main` plus the program): 91 + 2 = 93. The guard counts every
`harness = false` target as one, so the exception needs no list in the tool either.

Every caller that names a test file breaks when the file stops being its own target
(`--test alarms` finds nothing). The same crate's commit rewrites each one to
`--test main <module>::` (a filter on the module path), never leaving a second target behind.
A caller naming a target in a crate with one test file, or a `harness = false` target, keeps
its name (`--test fixture_package`, `--test witness_fixture`, `--test pipe`, kyubi-kafka
`--test conformance`). A filter that is a plain substring still matches under the module
path; an `--exact` name does not, and becomes `<module>::<name>`.
Callers on origin/main today (whole-repo search, tasks/done history excluded as record):
- `.github/checks.toml` lines 4, 11, 14, 20, 23, 1182, 1186 (several `--test` per entry
  become one `--test main` with the module filters);
- `.github/workflows/check.yml:59` and `:123`, `chaos.yml:49`, `storage-contract.yml:48`;
- `tools/repeat-load.toml` lines 16-17 and 28-29 (array form, target `session`), 37-38
  (`setup`, `configuration_input`, `fixture_package`), 46-47 (`profiles`), 49-50
  (`--test profiles --test conformance`);
- `tools/affected.py:139`, `tools/rules-rollback.py:17`, `tools/stress/rules.py:3` (docstring
  and the executable it runs), `tools/stress/translation.py:23` and `:29` (picks the
  artifact whose target name is `contract`), `tools/command-demo/check-settings.py:81`,
  `connectors/java-plc4x/tests/rehearsal.py:51` (`package_driver_host`);
- `tools/smoke/run.py:305` (key `contract_test`, default `conformance`), `:314` (builds that
  target by name) and `:317` (keeps the artifact whose target name equals it): the key
  names the target, so its values change too: `contract_test = "conformance"` in the
  `smoke.toml` of kyubi-cx-names, kyubi-l5x-names, kyubi-plcopen-names, native-emaint,
  native-maximo, native-openmaint (2), native-rest-business, native-sap (5), native-tulip,
  template-business and template-names under `connectors/` (16 entries), and the
  `contract_test="business_contract"` case in `tools/smoke/test_run.py:107`. Run.py then
  passes the module filter beside `--test main`;
- `.github/checks.toml` `[[expected]]` entries: 163 entries whose `target` key names one of
  25 test files (`session` 30, `reconnect` 18, `http_read` 14, `browse` 12, ...; the two
  `kyubi_base` entries are the library and stay); each becomes `target = "main"` with
  `name = "<module>::<test>"`, since `tools/checks.py:121-151` matches package, target and
  name exactly and fails on an expected test that did not run;
- `Makefile:62`, `tools/test-linux.ps1` (lines 46-72, including its `cargo_exact` helper
  calls, which list with `--exact`), `chaos.yml:49` (`-- --exact`),
  `tools/rules-rollback.py:18` (`--exact`), `tools/stress/translation.py:36` (`--exact`);
- the "Run:" lines in test-file comments: kyubi-bin pilot_walk.rs:17 and profiles.rs:2,
  kyubi-connectors history_probe.rs:37/168/226 and read_only_session.rs:5, kyubi-mqtt
  kokonoe_soak.rs:16/38 and kokonoe_sparkplug.rs:1171, kyubi-opcua-write simulator.rs:4,
  native-mysql names_walk.rs:5, native-postgres contract_walk.rs:6 and majors.rs:7,
  native-sql-in postgres.rs:3, native-sqlserver names_walk.rs:5;
- docs naming `--test <name>`: `docs/adr/0008-opc-ua-connector.md:1130` (`milestone`),
  `docs/adr/0018-kokonoe-m6-design.md:72` (`kokonoe_integration`, `kokonoe_soak`,
  `kokonoe_run_soak`), and the tutorials: 024-context-as-tables.md:29-30,
  031-delivery-pace.md:50, 034-rules-run.md:63, 039-write-path.md:43,
  041-security-checks.md:24, 042-business-write.md:114, 050-grpc.md:10,
  051-websocket.md:10, 052-graphql.md:10, 054-message-format.md:19-22,
  054-who-owns-a-point.md:56/79/80, adapter-native-emaint.md:54,
  adapter-native-http-json-write.md:40/53, adapter-native-openmaint.md:58,
  declared-operating-policy.md:13, destination-host.md:82/124, refused-records.md:51/79/135-137,
  source-safety.md:24/49, sparkplug-in.md:71, sparkplug-templates.md:30/53/75,
  typed-list-settings.md:10, update-downloads.md:12 (031-delivery-pace.md:69 and
  045-health-guard.md:84 name a one-file crate and a `harness = false` target: unchanged);
- tests that start their own executable through `current_exe()` and pick tests by bare name:
  kyubi-command execution.rs:648, kyubi-ingest-json http_read.rs:870 and outbox.rs:209/304,
  kyubi-mqtt installed.rs:344, kyubi-rules-engine crash.rs:180, kyubi-security
  secret_key_race.rs:44, kyubi-wal crash.rs:122 (all `--exact <name>`), and two that run the
  whole executable with only `--skip`: native-http-json conformance.rs:133 and native-webhook
  typed_readings.rs:255 (the latter 50 times). After the move each would run nothing or every
  test of the crate. Each passes `--exact` with the name built from `module_path!()` (crate
  root segment dropped), never a literal module name, and the `--skip`-only runs add the
  module filter. `connectors/tests/conformance.py:161` runs the executable given as `--test`
  (a path) with no filter; it gains the module filter the same way;
- `crates/kyubi-connectors/Cargo.toml:9-11`: `[[test]] package_driver_host` with its path in
  `connectors/java-plc4x/tests/host.rs`; it becomes a module of that crate's `tests/main.rs`
  (`#[path]`), and rehearsal.py follows.
`testdata/source-conformance.json` names no target (timings only); no Makefile, shell or
workflow file names a target in another form; `tools/checks.py` and `tools/trim_build.py`
read target names generically and need no code change (checks.py's data does, above).
Searched and needing nothing: kyubi-gateway src/peer.rs:536 and lease_walk.rs:101 find
program binaries (`kyubi`, `kyubi-broker`), not tests; kyubi-process src/lib.rs:477/550 and
kyubi-base full_output.rs:95 re-run a library unit-test executable or a one-file crate's;
`CARGO_BIN_EXE_*` names programs.

Moving files one directory down also breaks relative paths inside them: 60 test files use
`include_str!`/`include_bytes!`/`#[path]` with `../` or sibling paths (for example
kyubi-bin `profiles.rs` reading `../profiles.toml`, `adapter_packages.rs` with
`#[path = "../../kyubi-context/tests/support/schema.rs"]`); `crates/kyubi-push-source/src/lib.rs:835`
has `#[path = "../tests/installed.rs"]`; `crates/kyubi-connectors/tests/architecture.rs`
lines 1326-1371 name `tests/describe.rs`; `tools/rules-kat.py:37` writes
`crates/kyubi-core/tests/rules_known_answers.rs`. Each crate's commit rewrites these to
`env!("CARGO_MANIFEST_DIR")`-based or corrected paths; comments that name a test file
(`tools/kat`, `config/interop.toml:15`) follow the move.

The check each crate's commit must pass (and the guard in `tools/affected.py` runs) searches
every tracked file except `tasks/done/` for the old target names in all three forms: the
flag form (`--test[ =]+<name>`), the array form (`"--test"\s*,\s*"<name>"`, either quote),
and any key whose name ends in `_test` or contains `test_target` with a string value naming
a test target (`contract_test = "conformance"` style, TOML or JSON), plus code that compares
an artifact's `target.name` with a literal. It also catches `"--test",` with the name on a
following line or held in a variable (kyubi-lease src/testing.rs:266 passes `target`): such
a builder is then followed to its callers, so every `test_program("<package>", "<target>")`
call's literals are checked as target names; a `target = "<name>"` key beside
`package = "<package>"` (checks.toml `[[expected]]`); and `--exact <name>` (in a command,
an args array, or a `current_exe()` re-run) whose name has no `::` in a crate that now has
one `main` target. Any hit naming a target that no longer exists fails the commit. trybuild cases (read_only_session) keep their `tests/ui` paths relative to
the crate, not the moved file.

The guard lands with the first crate's commit, not at the end: `tools/affected.py` counts
test link targets from the manifests (files in `tests/`, `[[test]]`, `test = false`, libraries
and programs; no compile) and fails above the number in `tools/build-footprint.json`. Every
later commit in steps 1 and 6 lowers that number in the same commit, so it only goes down.

Risk: tests that relied on running in their own process (process-wide state, env vars,
current directory, a global logger, one port). Those are faults (rules: races are faults):
fix them in the crate's own commit, never split them out again. Order: largest first
(kyubi-bin, kyubi-connectors, kyubi-ingest-json), one crate per commit.

**2. One feature set per dependency.** The workspace entry names the full feature union
for tokio, reqwest, tokio-util, futures-util, rusqlite and rustls/tokio-rustls; crates write
`x.workspace = true` and add no features. The own pins of reqwest in kyubi-http-sink,
native-influxdb, native-notify and native-webhook go too.

tokio's workspace entry is the union of what programs need and excludes `test-util` (it
changes timer behaviour and must never reach a program). Test crates add it in
`[dev-dependencies]` only, plus kyubi-sink-process's `test-support` feature
(`tokio/test-util`), which is itself only switched on from dev-dependencies. The guard in
`tools/affected.py` fails when a crate adds a feature to a workspace-pinned dependency, with
exactly one allowance: `test-util` on tokio, in `[dev-dependencies]` or a `test-support`
feature. No other exception list.

One crypto provider, ring, chosen per client, never by a process-wide `install_default`:
- rustls: `ring` instead of `aws_lc_rs` in kyubi-protocol and native-notify. kyubi-protocol's
  `client_config` (src/tls.rs:58) already builds with `builder_with_provider`; the provider
  there becomes `rustls::crypto::ring::default_provider()`, and every other TLS client is
  built through that function or the same pattern.
- reqwest: the workspace pin moves from `rustls` to `rustls-no-provider`, which keeps
  rustls-platform-verifier (OS trust store) and drops hyper-rustls's aws-lc-rs. Each client
  is given its config with `ClientBuilder::tls_backend_preconfigured(config)`, the config
  built by kyubi-protocol with the ring provider and a rustls-platform-verifier `Verifier`
  using that same provider. kyubi-http-common is the single place reqwest clients are built
  for adapters; kyubi-ask, kyubi-host, kyubi-lease, sealed-link and the rest call it or the
  kyubi-protocol function. A test per client crate proves a built client connects to a local
  TLS server; the guard (step 7) proves `aws-lc-rs` is absent from that crate's
  `cargo tree -e features --target all`.
- tiberius 0.13 (native-sqlserver, native-sql-in): its `rustls` feature takes tokio-rustls
  with default features, which include `aws_lc_rs`; we cannot switch that off from our side.
  The connection is still handed a ring `ClientConfig`, so one provider runs, but aws-lc-rs
  stays compiled in those two crates until upstream sets `default-features = false` (we open
  the issue/patch upstream; no fork, no `[patch]`). The guard counts compiled providers per
  built crate and allows aws-lc-rs only under tiberius.

PostgreSQL (native-postgres, native-sql-in) moves from native-tls to rustls with
tokio-postgres-rustls, ring provider, and rustls-platform-verifier, so it keeps trusting the
OS store exactly as native-tls does today (no bundled webpki-roots). `sslmode` stays what
the code sets now (`require` with TLS, `disable` without, native-postgres src/lib.rs:72/85,
native-sql-in src/db.rs:143). Merge proof, on Windows, Linux and macOS: a test PostgreSQL
with a certificate from a private CA given as the verifier's extra root; (a) connects with
`sslmode=require`; (b) a SCRAM-SHA-256 user with `channel_binding=require` logs in, proving
tls-server-end-point binding works over rustls; (c) a certificate from an unknown CA is
refused; (d) `sslmode=disable` sends no TLS. If (b) fails on any one system, PostgreSQL
keeps native-tls and the design says two TLS stacks (rustls, plus the OS stack for
PostgreSQL only) with that reason; OpenSSL from source stays only for rdkafka either way.

rusqlite leaves kyubi-config (hole 59 step 6): config reads files, a store crate owns SQLite.
`test-support` helpers stay, but program builds and test builds use separate target folders
(step 5) so the two feature sets never evict each other. Alternative considered: a generated
"workspace-hack" crate (cargo-hakari). Rejected: one more tool and crate to keep in step;
pins are plain TOML.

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
(reqwest and parquet use 0.23). Not ours: the RustCrypto 0.10
line (rsa 0.9, sha2 0.10, hmac 0.12, x509-cert 0.2) comes from async-opcua, which we never
modify (MPL exception); rustls-webpki 0.102 from rumqttc 0.25; windows-sys 0.52 from ring;
these wait for upstream. Duplicates are counted from what is built, not from Cargo.lock:
`cargo tree -d --target all -e normal,build,dev` over the workspace (resolves, never compiles).
The lock holds packages no build uses (termwiz is locked but never built, so it is not a
target here; quinn sits in the lock only as reqwest's unused http3 option). deny.toml
`multiple-versions` stays `warn`; the guard in step 7 holds the built count, so the number can
only go down.

**7. Baseline, target and guard.** `tools/build_footprint.py` (new, Python) records to
`tools/build-footprint.json` per host: clean build time, peak RAM, target folder size, test
link targets, duplicate-version count, distinct feature sets of pinned dependencies.
It runs nightly, not per merge. Its static part (manifests plus `cargo tree`, which resolves
but never compiles; seconds) runs in `tools/affected.py` on every check and fails when test
link targets (guard already in place from step 1), built duplicate versions, feature sets of
pinned dependencies or compiled crypto providers go above the recorded number. Lowering the
number is part of the commit that earns it. The first run records the built-duplicate
baseline; the 53 below is the lock's count, an upper bound.

| Measure | Baseline | Target |
|---|---|---|
| Test link targets | ~475 | ~242 |
| Integration-test executables | 292 | 93 (91 + two `harness = false` programs) |
| Duplicate versions, built (`cargo tree -d --target all`) | first guard run records it (lock says at most 53) | under 25 (rest upstream) |
| Crypto providers running | 3 | 1, ring (+ OpenSSL for rdkafka only); aws-lc-rs still compiled under tiberius until upstream |
| tokio feature sets | 42 | 1 |
| Target folder after full test build | 27-32 GB | under 8 GB (`max_target_gb`) |
| Clean build time, peak RAM | first nightly run records them | measured, not guessed |

## Blast radius

Step 1 touches every crate's tests (moves, no logic changes); merge conflicts with lanes
editing tests: do one crate per commit, smallest-conflict first; the CI, smoke, stress and
demo scripts listed in step 1 change with the crate they name. Step 2 changes which TLS code
runs in every HTTP client (reqwest), the PostgreSQL, SQL Server and notify adapters and
kyubi-protocol's users: their TLS tests, and the PostgreSQL private-CA proof, must pass on
Windows, Linux and macOS before merge. Steps 3-5 change only build hosts and tools; plants
and installers are untouched. Step 6 bumps dependencies: read their change logs; crossterm
touches the terminal screens.

## Not covered

Release build size and time (release.yml), the web build (npm), Docker images, CI minutes
(hole 27), a remote shared cache across hosts, splitting kyubi-bin's 27 test files by
behaviour (they become modules, not fewer tests), compile time of our own code (a separate
measure once the copies are gone), and whether the 52 programs should be fewer.

## As built (main-work/build-speed, 2026-12-01)

One commit per step; steps 3 to 5 share one commit because they edit the same two tools.
Measured on the cloud server (12 cores), clean target, `cargo test --workspace --no-run`,
`CARGO_BUILD_JOBS=6` both times, `KYUBI_BUILD_HOST` unset:

| Measure | Before (origin/main c9ceedb06) | After |
|---|---|---|
| Wall time | 467 s | 420 s |
| Test executables linked | 477 | 192 |
| Integration-test executables | 292 | 93 (91 crates + the two `harness = false` programs) |
| Target folder | 20,070 MB | 13,608 MB |
| Tests listed (`--list`) | 3,921 | 3,908 |
| Built duplicate versions (`cargo tree -d`) | 44 | 43 |

The listed tests differ in four crates and in no other: kyubi-connectors 304 to 286 (three
tests in `tests/support` were compiled into seven test programs and listed seven times; they
are one copy now), kyubi-mqtt +1 (the memory-bound test now starts a child process of its own),
kyubi-protocol +3 (the new TLS configuration), native-postgres +1 (the TLS proof, ignored).

Where the build differs from this page:

- The 242 estimate counted every program as linked. 53 programs and 35 libraries carry no
  test, so they are `test = false` too: 192 test executables, and the guard records 192.
- Time fell 10%, not by half: compile time of the workspace's own code and of dependencies
  dominates a clean build, and linking was a small part of it. The target folder is 13.6 GB,
  not under 8 GB: the dev profile keeps `line-tables-only` for our code, and 192 test
  executables remain. Neither was reached; both are measured, not guessed.
- Not measured: mold or lld (no `[hosts]` table was selected for the measurement; mold and
  sccache are installed on the server) and the sccache hit rate. The 50% rule needs two builds
  of one branch in a slot; it is still to run.
- tiberius 0.13 takes no `ClientConfig`: it builds its own and falls back to aws-lc-rs unless
  a process default is installed, which this design forbids. So SQL Server connections run
  aws-lc-rs, and the guard allows aws-lc-rs only in a crate that builds tiberius
  (native-sqlserver, native-sql-in). Every other crate compiles ring alone.
- rumqttc's `use-rustls` feature takes tokio-rustls with default features (aws-lc-rs) and was
  not on this page's list; the workspace now asks for `use-rustls-no-provider` and every MQTT
  client already hands rumqttc a ring configuration.
- PostgreSQL moved to rustls. The proof against a real PostgreSQL 16 with a private
  authority passes on Linux: (a) require connects, (b) SCRAM-SHA-256 with
  `channel_binding=require` logs in, (c) an unknown authority is refused, (d) `sslmode=disable`
  sends no TLS (`cargo test -p native-postgres --test main -- tls_walk:: --ignored`). It was not
  run on Windows or macOS (no PostgreSQL there); both compile.
- Tests that relied on a process of their own were fixed, not split: the memory-bound TLS
  test runs its load in a child process, the WAL's global event capture and every shared
  `support`/`common` module are loaded once per crate (clippy `duplicate_mod` forbids loading
  one file twice), and native-http-json's conformance driver counts the tests outside its
  module as filtered out.
- Host-side limits (`LimitNOFILE` in a systemd unit, `SoftResourceLimits` in launchd) are not
  in this repository: `tools/build_setup.py` raises the soft open-file limit toward the hard
  limit and refuses to build when it stays below 8192.
- `tools/rules-rollback.py` named a test target that no longer existed
  (`kyubi-wal --test rules_logs`); it now runs the real one in kyubi-bin. The guard found it,
  and one stale line in `tools/test-linux.ps1` that I removed.
- `tools/stress/test_stress.py` has one failing case on origin/main already
  (`test_case_duration_and_restart_reserve_are_captured_without_changing_defaults`); not touched.
- The `canonical-order-test` feature of kyubi-rules-lang switched serde_json
  `preserve_order` on from a manifest, which the one-feature-set rule forbids; the same run is
  now `cargo test -p kyubi-rules-lang --features serde_json/preserve_order`.
