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
5. Auto-clean (main-work/build-cache-keep): `tools/affected.py` and `tools/build_setup.py` make
   room for the profile about to build, keeping the cache when it fits. The room needed is
   `reserve_gb` plus `warm_build_gb` (profile already built) or `cold_build_gb` (not built), in
   `tools/build-budget.toml`. Below it, other profiles' incremental caches, other profiles, other
   targets and loose files go first; the building profile goes last, only when the disk cannot
   hold it otherwise. Nothing is removed while a cargo build holds a `.cargo-lock`. Every removal
   is logged with its size and reason; `python3 tools/build_budget.py clean --profile release
   --dry-run` shows the decision without removing anything.
6. CI: a workflow builds and checks every push on Linux (fmt, clippy, architecture,
   `tools/affected.py`), Windows and macOS nightly, with a cargo cache, and fails when the target
   size or build time exceed `tools/build-budget.toml`.

## Targets (settings, `tools/build-budget.toml`)
Target ≤ 8 GB after a full test build; merge check ≤ 30 min; release ≤ 15 min. Measured here
(4 cores, 15 GB RAM) before and after; the owner's laptop numbers come from the reviewer.

## Don't
Change product code; skip, merge away or rename a test; weaken a check to meet a budget.

## Result
