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
