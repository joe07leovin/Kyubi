# Core split: a small contract, features in their own crates
Status: BRIEF (owner 2026-11-20, designed step by step with the owner: "we do the proper way")

Branch: main-work/core-split, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/core-split.md and tasks/lanes/core-split.md on branch main-work/core-split, then build it.`
Design: docs/designs/core-split.md (measured reach table, module -> crate map, open records,
the three cycles, order, rules, proof).

## Why
A change to kyubi-core reaches 69 of 72 crates, so every lane retests the whole workspace
(3-4 hours a night run) and lanes collide. The core holds every feature, and its record enum is
a closed list of every record kind.

## Build (one commit per step; each commit passes `python tools/affected.py`)
1. 3a: the architecture tests of the design's Rules section, with a "still in the core" list
   that may only shrink. Commit and push this first, alone.
2. 3b: break the three cycles inside kyubi-core (design, Step 2). No move yet.
3. 3c: open records inside kyubi-core (design, Step 1): envelope keeps the body as bytes,
   `RecordKind` per kind, `kinds.toml`, named kind 255, site in the frame header for new
   writes, the old-layout reader. The old-log test passes byte for byte.
4. 3d: move each group to its own crate, smallest reach first (business, commands, rules,
   context, history, leaves, adapter contract last). One commit per group, every import fixed in
   that commit, no forwarding re-exports, no logic change in a move commit.
5. 3e: lock: list empty and required empty; core size cap; reach table and night-run time
   measured and pasted in Result.

Not in this lane: kyubi-fs, kyubi-wal, kyubi-process, kyubi-config (next lanes, same method);
the CLR fix. No rule in architecture.rs is widened; any list there only shrinks.

## Load and security (rules 14)
In the design's Proof section: old log byte for byte, unknown kind kept and verified, body that
lies about its length, oversized named kind, code collision. Each is a test named in Result.

## Done when
All steps pushed and each passed its affected run; Result has the reach table before and after,
the night-run time before and after, the rules-replay time before and after, and the tests for
each Proof line.

## Result
Proof runs are Linux (container, 4 cores, overlay disk); the reviewer runs Windows. Each line
is `python3 tools/affected.py` against origin/main with CARGO_INCREMENTAL=0,
KYUBI_SKIP_DOCKER_TESTS=1, KYUBI_TEST_PLUGIN_PYTHON and KYUBI_PARQUET_DUCKDB_PYTHON set, USER set.
Expected failures (the log refuses this overlay storage, check left unchanged), by name:
`kyubi-base run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`.

### 3a rules first
Changed: crates/kyubi-connectors/tests/architecture.rs (one `CORE_FAMILY` list with tiers:
where a rule admits kyubi-core it admits the family crates a crate uses, nothing else; Rules 1
modules: contract list + `STILL_IN_CORE` (38, may only shrink, a stale entry fails); Rules 1
words: `STILL_NAMED` (25 file/word pairs in record.rs, ports.rs, envelope.rs, may only shrink);
Rules 2: `CORE_LINES_CAP` 20,358 (today, sub-folders included); Rules 3: tiers depend downward,
feature -> feature only from `FEATURE_USES`; Rules 4: no cycle over every dependency kind;
Rules 5/6: config/kinds.toml (32 kinds, owner kyubi-core today) equals the registered kinds,
codes unique, 255 never listed, and no other crate turns a code into a kind).
Reach before (path deps of every kind, itself excluded): kyubi-core 68, kyubi-fs 63,
kyubi-process 53, kyubi-wal 52, kyubi-config 47 of 72.
Affected run: fmt ok, clippy ok, architecture ok (28 passed), tests 781 passed, 1 failed (the
storage refusal above). `AFFECTED RUN FAILED: base origin/main, 11 crates` for that one only.

### 3b the three cycles
Checked from real uses (`crate::` paths and root re-exports): adapter <-> operations is inside
the adapter contract group, so no link crosses a group. configuration <-> backfill: backfill
now owns its dedupe default (generated into its own planner defaults, read from the same host
setting); configuration keeps `PlanningPolicy::backfill_config()`, one way (adapter contract ->
history, now named in the design's declared list). adapter -> business: `AdapterManifest.business`
became `sections` (an open table by name); `DeclarationSection` (core ports) is how a crate
registers a section; business registers `business`. A broken business section is now refused
when the business view reads it (`section::<T>()`), not at install; install still refuses a
section that is not a named table. Tests: template-business `declaration_section` (TOML round
trip, a refused section, a malformed one). Core lines: 20,443, under the 3b/3c ceiling (owner
2026-11-20: 21,000 until 3e).
Affected run (69 crates, 42 min): fmt ok, clippy ok, architecture ok, tests 2,270 passed,
2 failed: the storage refusal above, and `kyubi-nexo tests::restart_mid_batch_and_month_of_contacts_keep_one_bounded_site_state`
("lock is held by another writer" on restart). It passed in the run before and in 3 reruns on
its own: an intermittent fault in that test or its restart (not touched here), reported, not fixed.
`AFFECTED RUN FAILED: base origin/main, 69 crates, head 3b218be` for those two only.
