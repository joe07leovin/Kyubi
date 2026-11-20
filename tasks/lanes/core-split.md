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
(builder fills in)
