# Keep the build cache within its budget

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
