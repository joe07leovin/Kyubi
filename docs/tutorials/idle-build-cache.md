# Keep the build cache within its budget

The cache is like a workbench: keep recently used tools close and clear older duplicate
outputs when it fills. Before a local build, from this checkout, run:

```text
python tools/trim_target.py --dry-run
python tools/trim_target.py
```

Use the configured Python interpreter (Python 3.11 or later). This starts no Rust build.
The dry run plans removals; the second command applies them.

Which target: this checkout's `target/`, or `CARGO_TARGET_DIR` when it is set, or each
`--target <folder>` you give (repeat it for every build folder on the machine). A folder
elsewhere is trimmed only when it carries Cargo's own `CACHEDIR.TAG` marker; anything else is
refused and left as it is. One refused folder does not stop the others; the run exits 2.

When it refuses: a build is using that target (one of its profile locks is held). A build on
another target of the same machine no longer stops it (hole 59: on a build machine some
build is always running, so the old machine-wide rule meant it never trimmed). Add
`--machine-probe` for the old rule. Do not kill a build to make room.

Limits live in `tools/build-budget.toml`: `max_target_gb` triggers eviction;
`target_cache.keep_gb` is the lower size to retain; `scan_entries` bounds inventory;
`probe_timeout_seconds` bounds one process-state probe; `floor_gb` (or the machine's
`KYUBI_BUILD_FLOOR_GB`) is free disk no build may take. Changes apply on the next call.

Expect one result per target with `target`, `before`, `after`, `removed` and `dry_run`. Sizes
are logical bytes, matching the existing build budget; hard links and compression can change
physical space reclaimed. At or below the cap nothing is removed. Above it, dependency outputs
are chosen by their most recent recorded access or modification time until the keep size is
met. Operating-system access-time policy affects how well reads are recorded.

The tool takes Cargo-compatible profile locks for the whole trim, so a build of the same
target waits until it is done. Build-script output, fingerprints, incremental state,
binaries, logs and data remain outside this dependency eviction policy. Linked trees, changed
files, an active trim, an inventory over budget, or protected output that alone exceeds the
keep size produce `CACHE TRIM REFUSED` and exit 2. No automatic whole-target removal is
performed.

## Run it on a timer

A build machine runs it on a timer for every build folder it holds. It only removes files and
never stops a process, so it is safe beside a running plant. macOS (launchd), every 30 minutes:

```text
<key>ProgramArguments</key><array>
  <string>/usr/bin/python3</string><string>/path/to/checkout/tools/trim_target.py</string>
  <string>--target</string><string>/path/to/one-target</string>
  <string>--target</string><string>/path/to/another-target</string>
</array>
<key>StartInterval</key><integer>1800</integer>
```

Linux: the same command from a systemd timer; Windows: from Task Scheduler.

## The check run builds once per machine state

`tools/affected.py` builds every test program of the workspace in one build (one feature set)
and runs the affected packages' programs, then trims its target and fails when it is still
over `max_target_gb`. Building only the affected packages resolved different features for the
shared crates on every subset, and each feature set was another copy of every program: one
build folder on the build machine held 1,112 test executables for 364 distinct programs.
It refuses to start when free disk is below `floor_gb` plus the room the build needs.

Try the disposable cache fixtures without a compiler:

```text
python -m unittest tools.tests.test_trim_target -v
```

Expect the cases for ordered eviction, dry run, Cargo refusal, real profile locks, external
targets with and without Cargo's marker, a lock held on another target, changed file
identity, native process probing and foreign-link preservation to pass. Fixtures own their
files; this command does not evict the checkout's build artifacts.
