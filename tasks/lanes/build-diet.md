# Build diet: smaller target folder, faster merge checks
Status: BUILDING

Branch: main-work/build-diet, from main. Never push to main. Tools, Cargo files and CI only;
test files only move into test modules.

## Why
The shared build folder fills the disk (20–24 GB after a full test build) and a merge check
takes most of an hour. Every `tests/*.rs` file is its own binary linked against the whole
dependency tree; the target folder is mostly those links.

## Build (each step pushed)
1. `cargo build --timings`: the 10 slowest crates and dependencies, in the Result.
2. One integration-test binary per crate: `tests/*.rs` → `tests/all/main.rs` + one module per
   file; every test keeps its name under its module path (`architecture::…`). kyubi-core and the
   `*-contract` crates are not touched (rules); `[[test]]` binaries with `harness = false` stay
   separate. Tools and rules that name a test binary are updated.
3. Profiles: `[profile.dev]` and `[profile.test]` build with `debug = "line-tables-only"`,
   dependencies without debug info; check runs build with incremental off.
4. sccache: `tools/build_setup.py` sets `RUSTC_WRAPPER` when `sccache` is on the path, and
   says nothing when it is not.
5. Auto-clean: `tools/affected.py` and `tools/build_setup.py` clean the target folder when
   free disk is below `min_free_gb` in `tools/build-budget.toml` (default 30), with a log line.
6. CI: a workflow builds and checks every push on Linux (fmt, clippy, architecture,
   `tools/affected.py`), Windows and macOS nightly, with a cargo cache, and fails when the target
   size or build time exceed `tools/build-budget.toml`.

## Targets (settings, `tools/build-budget.toml`)
Target ≤ 8 GB after a full test build; merge check ≤ 30 min; release ≤ 15 min. Measured here
(4 cores, 15 GB RAM) before and after; the owner's laptop numbers come from the reviewer.

## Don't
Change product code; skip, merge away or rename a test; weaken a check to meet a budget.

## Result
