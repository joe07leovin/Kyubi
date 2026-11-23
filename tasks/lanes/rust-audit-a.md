# Rust audit, part A: fixes from the reviewer's audit of main (2026-11-22)
Status: BUILT 2026-11-22 (item 3: the per-tick clone; flat whole ticks proposed as the next step, see Not covered)

Branch: main-work/rust-audit-a, from origin/main. Never push to main.

## Items
| # | Item | State |
| --- | --- | --- |
| 6 | front_door_writes.rs: approvals ordered by wall clock with a process-static LAST; after a restart or a clock step an approval can sort before its request | done: a command is left after every command still waiting in the inbox (read from the inbox itself), never before the clock; one at a time |
| 3 | kyubi-rules-engine runtime.rs begin() clones the whole state every tick | done for the clone: the window-sized parts (reading histories, reading-time index, retained evidence) are journalled like the slots; the rest of the clone is small and fixed. Not yet flat per tick: see Not covered |
| 7 | book.rs caches the shipped expression_depth while the engine uses the site's | done: the book reads the site's settings once with itself and passes its limits down; a site settings file that cannot be used is said once per run |
| 10 | plain fs::write in role.rs, scan.rs, sql-sink profile.rs, deploy bundle.rs → kyubi_fs::save; ontology_proposals.rs private append log | done |
| 8 | native-mqtt-in had no [lints] | done |
| 9 | inline :02x hex encoders → kyubi_fs::hex; the write_atomically alias dropped and callers renamed | done |
| 12 | live.rs REMEMBERED grows forever; uploads/index.jsonl read unbounded | done: remembered replays bounded by `replays_kept` (rules-runtime.toml; optional, a site file from before takes the shipped value); the index read within `document_bytes`, a larger one not read |
| arch | every crate has lints; hex text outside kyubi-fs; plain fs::write/File::create outside kyubi-fs and the WAL (a list that may only shrink) | done |

## Decisions (the safer option)
| # | Decision |
| --- | --- |
| 1 | The health file of `kyubi status` is a snapshot the run rebuilds: `kyubi_fs::replace` (atomic, not flushed); every other converted write is `kyubi_fs::save`. |
| 2 | The ontology proposals file is no longer appended to: one line per word, rewritten whole through the safe-save when a word is new or changed (bounded by the words there are; a crash leaves the old list or the new). Files from older versions (several lines per word) read as before. Not made sealed records: it is a working list for whoever keeps the ontology, not evidence. |
| 3 | `write_atomically` (kyubi-fs, and kyubi-base's anyhow wrapper in mapping_export) are gone: callers use `kyubi_fs::save` / `mapping_export::save`. |
| 4 | Hex: kyubi-core's Hash32 display stays (core sits below kyubi-fs); every other encoder uses `kyubi_fs::hex::encode`. Tests' own fixtures are not production code and are not scanned. |
| 5 | kyubi-bin, kyubi-fs and kyubi-host keep their own lint tables (they isolate a Win32 `unsafe`); the lints test accepts the workspace's or both own tables. |
| 8 | Undo by journal, not copy-on-write: an `Arc` copy-on-write would still copy a touched channel's whole window on its first write in each tick. Each window-sized structure records what the tick changes (added at the end, pruned with where it stood, gaps closed, channels created or removed) and undoes it newest first; a pruning pass is delimited so its indices are restored against the list it saw. |
| 7 | The approval ordering comes from the inbox's own waiting files, not from a remembered counter: the approval already names its request id, and the inbox is the only place where the two could be read out of order. |
| 6 | Plain writes still allowed, each with why (PLAIN_WRITES in the architecture test, may only shrink): the updater's streamed download, the OPC UA lock file, the two conformance harnesses' control files, the never-shipped context bench. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| Items 8, 9, 10 and the three architecture checks | architecture 37 ok (a stale PLAIN_WRITES entry is refused: seen); clippy workspace clean; base, role-screen, config, mqtt, sql-sink, deploy, clr, ingest-json, documents, security, learning, front-door, sink-process, fs, native-mqtt-in, gateway, host, write-suggest tests ok but the known run_kokonoe failure | part 1 |
| Items 6 and 7 | role-screen `a_command_is_left_after_every_waiting_one_even_after_a_restart_or_a_clock_step`, role-rules `the_book_reads_rules_with_the_sites_own_expression_depth`; role-screen and role-rules tests, clippy ok | part 2 |
| Item 12 | role-rules `remembered_replays_stay_within_their_setting`; role-rules and role-screen tests, clippy ok | part 3 |
| Item 3 (the clone) | rules-engine `a_tick_rolled_back_leaves_the_histories_exactly_as_they_were` (a mutation that skips restoring pruned readings fails it), `a_rolled_back_tick_leaves_the_evidence_exactly_as_it_was`, `opening_and_sealing_a_tick_costs_the_same_however_large_the_retained_window` (window x100: about the same; with one copy of the histories put back it took 30 ms -> 5.9 s and failed); rules-engine, role-rules, architecture tests and clippy ok | part 4 |
| Proof after merging origin/main | `tools/affected.py --base origin/main` (97 crates): fmt, clippy, architecture ok; tests 2684 ok, 1 failed: the known `run_kokonoe::collector_delivery_follows_synced_appends…` (fails on main too); the web step did not run after the tests step failed (nothing under web/ changed) | proof |

## Not covered
- A tick is not yet flat in the retained window: besides the clone (now gone), each tick still
  walks the whole window three times: `World::prune` (every history's readings, then the
  reading-time index), the evidence keep-set built from every history, and the retained list
  scanned for the definitions it keeps. Flat ticks need incremental retention (a reference count
  per evidence record, updated as readings enter and leave the window, and pruning by time order
  from the front). That is a change to what the engine keeps, not only how it undoes, and is
  proposed as its own step with its own soak test over a whole tick.

Screens' scale test (reviewer 2026-11-22): 20 runs each, origin/main 6.7–9.0 s (overview 263–322 ms), this branch merged with main 6.7–7.2 s (238–327 ms): not slower. The 1 s wall-clock bounds depended on the machine; the test now bounds the work done, items the looks visit (overview at most two passes over points and rows, a readings page one pass over the points, the unsure list never the points), counted by the front door (`visited`).
