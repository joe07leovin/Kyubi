# Build footprint: one test program per crate, one version per dependency

The workspace used to link 475 test programs and keep several copies of the same library.
Now each crate links its integration tests once, and each shared library is built once. This
page tries each rule on your machine. It needs Rust and Python 3.11 or later; nothing here
changes a plant.

## 1. Count the test programs

```text
python tools/build_footprint.py measure
```

Expect two numbers: `test_link_targets` (every test program a full `cargo test --no-run`
links) and `integration_executables` (one `main` per crate, plus the few programs that start
themselves). Both are recorded in `tools/build-footprint.json`.

## 2. Add a test file the right way

Make `crates/kyubi-wal/tests/it/my_case.rs` with one `#[test]`. Cargo does not see it yet. Add
two lines to `crates/kyubi-wal/tests/main.rs`:

```text
#[path = "it/my_case.rs"]
mod my_case;
```

Run it by its module path:

```text
cargo test -p kyubi-wal --test main -- my_case::
```

A file placed straight under `tests/` would be a second test program. Run the guard and it
refuses:

```text
python tools/build_footprint.py check
```

Expect `integration_executables is 94, above the recorded 93`. Delete the stray file.

## 3. Find a stale command

Before the change, `kyubi-wal` had a test program named `reader`; now it is the module
`reader` of `main`. Put a command that still asks cargo for that old program in any tracked
file (the usual `cargo test`, `-p kyubi-wal`, then the flag that names a test program, then
`reader`) and run the guard. Expect `reader is no test target of kyubi-wal`. The fix is to
run `--test main -- reader::`. Remove the line again.

## 4. One feature set per dependency

`tokio`, `reqwest`, `tokio-util`, `futures-util`, `rusqlite` and every other third-party
entry in the root `Cargo.toml` name their whole feature list there. A crate writes
`tokio.workspace = true` and adds nothing. Add `features = ["rt-multi-thread"]` to one crate
and run the guard: it names the file and the feature. The one allowance is `test-util` on
tokio, in `[dev-dependencies]`.

## 5. Host settings

```text
KYUBI_BUILD_HOST=server python tools/build_setup.py -- cargo test --workspace --no-run
```

`tools/build-budget.toml` holds a `[hosts.<name>]` table per machine: linker (mold or lld on
Linux), jobs, link threads, build slots, sccache size. Expect a line `OK build slot N` on a
host with slots; a third build waits for a free slot. Unset `KYUBI_BUILD_HOST` and nothing
changes. On Windows and macOS no linker setting applies.

Rustflags are part of every cache key. Set them only here, never in a shell profile, or each
build in a shared folder rebuilds everything.

## 6. Check what the dependency tree builds

```text
python tools/build_footprint.py check --resolved
```

Expect `build footprint ok`. It resolves the tree (it compiles nothing) and fails when built
duplicate versions rise above the recorded number, or when a crate compiles a second crypto
stack: aws-lc-rs only under tiberius, OpenSSL only for rdkafka, no native-tls.

If anything above does not match what you see, the guard or this page is wrong; say so.

---

## Keep the build cache within its budget

The cache is like a workbench: keep recently used tools close and clear older duplicate
outputs when it fills. Before a local build, from this checkout, run:

```text
python tools/trim_target.py --dry-run
python tools/trim_target.py
```

Use the configured Python interpreter (Python 3.11 or later). This starts no Rust build.
The dry run plans removals; the second command applies them. Both refuse if Cargo is
observed running anywhere on the host or its state cannot be established. Let the existing
build finish before trying again. Do not kill another lane's build to make room.

Limits live in `tools/build-budget.toml`: `max_target_gb` triggers eviction;
`target_cache.keep_gb` is the lower size to retain; `scan_entries` bounds inventory;
`probe_timeout_seconds` bounds one process-state probe. Changes apply on the next call.
Only this checkout's `target/` is supported; an external `CARGO_TARGET_DIR` is refused.

Expect one result containing `before`, `after`, `removed` and `dry_run`. Sizes are logical
bytes, matching the existing build budget; hard links and compression can change physical
space reclaimed. At or below the cap nothing is removed. Above it, dependency outputs are
chosen by their most recent recorded access or modification time until the keep size is met.
Operating-system access-time policy affects how well reads are recorded.

The tool reuses Cargo-compatible profile locks, which keep same-target builders from writing
while trimming. It rechecks Cargo before removal. Build-script output, fingerprints,
incremental state, binaries, logs and data remain outside this dependency eviction policy.
Linked trees, changed files, an active trim, unknown process state, an inventory over budget,
or protected output that alone exceeds the keep size produce `CACHE TRIM REFUSED` and exit 2.
No automatic whole-target removal is performed.

Try the disposable cache fixtures without a compiler:

```text
python -m unittest tools.tests.test_trim_target -v
```

Expect the cases for ordered eviction, dry run, Cargo refusal, real profile locks, changed
file identity, native process probing and foreign-link preservation to pass. Fixtures own
their files; this command does not evict the checkout's build artifacts.


---

## Build lanes share one network test budget

The build host is like a car park: two lanes may prepare work together, but opening
all their test connections at once can use every local port. Compilation still
runs in parallel. Network-capable checks wait for one shared OS file lease, across
checkout folders; a second lane never starts those checks while the first holds it.

With the configured Python 3.11+ on any build host, from the checkout root, try the
disposable process controls:

```sh
python -m unittest tools.tests.test_test_resources
```

Expect zero failures and the negative-control message showing that the actual old
driver admits concurrent network phases. The controls start two real processes in
different working folders, prove waiting versus entry, allow compilation beside a
held test lease, and prove failure/cancellation/owner termination releases admission.
They use temporary files, no compiler, production account, plant or external server.

The normal build gate uses this automatically. Settings are in
`tools/build-budget.toml`, under `test_resources`: a host-wide absolute `lock_file`
(`~` expands to the build user's home), admission `wait_seconds`, `poll_seconds`,
and `parallel_steps`. Keep every checkout of both runner lanes on this gate version
and on the same lock path before qualifying concurrent operation. Existing older
gates do not participate in its lease; this change cannot control an unpatched lane.

A waiting lane prints `Waiting for shared network-test lease` once. It resumes after
release. An expired admission budget, missing/invalid policy or inaccessible lease
refuses the phase without running or retrying its command. Do not remove the lock
file to unblock a lane: the OS releases the lock when its owner exits, and replacing
its file could admit two owners. Commands that fail still fail; no retry is added.

The webhook's fifty fresh child-process rounds, encryption comparison, value and
evidence assertions remain unchanged. They run on the mini through the normal gate;
this process-control tutorial alone is not a passing webhook or cross-platform
runtime receipt. The reported client-side EADDRNOTAVAIL and existing shared listener
rule out assuming one new listener per round; live TIME_WAIT counts were not captured.
