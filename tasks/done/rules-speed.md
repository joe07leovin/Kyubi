# Rules engine speed: change only (report by exception)
Status: BUILT (brief: owner 2026-11-19: "take a leaf out of Sparkplug B, save only what changes";
roadmap: engine speed, target 2026-11-24)

Branch: main-work/rules-speed, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-speed.md on branch main-work/rules-speed, then build it.`

## Measured (main, 2026-11-19)
Load case (crates/kyubi-rules-engine/tests/bounds.rs, `lag_at_two_thousand_points_and_one_hundred_rules`,
fixtures/bounds.json: 2,000 points x 100 rules, every point changes every tick, 100 ticks):
- Cloud (Linux, 4 cores, earlier round): p99 13.6 s per batch, peak 3.9 GB.
- Laptop (Windows 16 GB, release, 2026-11-19): p99 29.0 s per batch, 100 batches in 2,531 s,
  20,000,000 results, test process 3.6 GB. Target: 250 ms (about 116x).

## Where the time goes (read from the code; prove with phase timings)
1. host.rs `advance`: `evaluate(engine.clone(), ...)` copies the whole Engine every tick (all
   200,000 slots, each with several maps) so a failed append can be undone.
2. runtime.rs next-wake (around line 851): walks every slot every tick and finds its plan by a
   linear search of the plans list: about 200,000 x 100 steps per tick for nothing.
3. Every rule result is sealed every tick (200,000 RuleResult records per second), unchanged
   or not.

## Decision (owner 2026-11-19): Sparkplug-style, only what changes
Like a Sparkplug birth then data: full state now and then, otherwise changes only.
1. Inputs: an index point -> rules that read it; a tick evaluates only rules whose inputs
   changed (plus rules whose time triggers or windows are due). Unchanged values trigger nothing.
2. State: no Engine clone. A tick evaluates against the engine read-only and returns a change
   set (touched slots, world updates, outputs). The change set is applied only after the
   durable append succeeds; on failure it is dropped. Same guarantee as today.
3. Wake-ups: one ordered queue of (time, slot) updated only for touched slots; plans found by
   index, never by search.
4. Output by exception: a RuleResult is sealed only when its value, truth or quality changes.
   A periodic rules checkpoint (the "birth": full state of every slot, interval and bytes from
   sealed settings, never a constant) lets any reader rebuild the result of every rule at every
   second as "last value". Incidents, actions and health keep their own records as today.
5. Slots compact: small vectors in place of per-slot maps where the keys are few and fixed.
6. Phase timings (inputs, evaluate, wake, encode, append) in the load case's JSON result.
7. Only if still over 250 ms after 1-6: evaluate plans in parallel, merged in a fixed order so
   output bytes are identical to the serial run.

## Proof (rules 14, 16)
- Load case p99 <= 250 ms on the laptop's release build, or the measured number per phase and
  the reason; resident peak before and after.
- Equivalence: a test rebuilds every rule's result at every second from checkpoint + changes
  and matches today's engine (from main) on the same input, record for record. A difference is
  a fault, never accepted silently.
- A realistic case beside the worst case: 2,000 points of which 5 % change per tick; work per
  tick scales with the changes (shown by the phase timings).
- The 30-day replay and the hundred-kills crash test give identical results; recovery from the
  last checkpoint forward still works with result-by-exception.
- Hostile: a rule set where everything changes every tick (the worst case) stays bounded in
  memory and backpressures the source, never drops.
- Rules: no hard-coded intervals or sizes (sealed settings), no protocol words, reuse of the
  existing checkpoint and settings records; `tools/affected.py` output pasted.

## Round 2 (owner 2026-11-19: "only CQRS makes sense here")
Push to main-work/rules-speed only. Remaining cost is per check (~10 µs: text-keyed maps, ~50
allocations, hashing per result). Design, CQRS:
1. Write side (truth, unchanged): the plant model graph and the sealed log of readings.
2. Read side (for speed): when plans compile, each plan's graph questions ("every pump on
   line 2") are answered once and the plan gets one flat table: a row per thing it applies to,
   a column per value or state it needs, positions instead of text inside the loop. Text only at
   the edges (records, screens). No per-slot maps, no allocation in the loop.
3. The read tables live in memory only and are derived: rebuilt from the graph and the last
   checkpoint, never stored. Each is stamped with the graph version it was built from; every
   result carries that stamp. A graph change rebuilds the affected plans' tables and swaps them
   in atomically (the CLR table swap pattern, reused); a tick never sees half of a swap.
4. Keep round 1's workers and change sets as they are; worker count stays a setting.
Not in this round (owner): grouping by state, a separate name dictionary.
Targets (reviewer 2026-11-19, on the builder's options): 250 ms p99 is for the 5 % case
(2,000 points x 100 rules, 5 % change per tick) on the laptop's release build, the reference.
The every-point-changes case is a stress test: bounded memory, nothing lost, the source slowed
by backpressure, catching up afterwards; its time is reported, not held to 250 ms. No per-tick
summaries in place of results. Record and chain format stay frozen (1A0). No new allocator now;
re-measure after this round.
Proof: round 1's equivalence file unchanged; worst and 5 % cases with phases; resident memory;
the time to rebuild after a large graph change (a new site's worth of things), measured; a swap
during load never mixes versions (test); laptop number.

## Result
Commit: see branch head. Changed: kyubi-rules-engine only (runtime, slots, host, world,
history, plan, checkpoint, evaluate), its tests, design §4.5 text.
Measured, this cloud box (Linux, 4 cores, release, 4 workers), 2,000 points x 100 rules:
- Worst case (every point changes every second, 100 batches): p99 1.93 s per batch (main on
  the same box: 10.19 s; 5.3x). Mean phases: evaluate 1,040 ms, encode 472 ms, inputs 25 ms,
  retain 21 ms, wake <1 ms; 200,001 records/tick (was 400,001: provisional+final per result).
  Resident peak 1.61 GB (main: 3.64 GB). Still over 250 ms; reason: each of 400,000 slot visits
  costs ~10 µs of worker time (string-keyed maps, ~50 allocations, SHA-256 per result key,
  lineage and envelope) and sealing is one hash chain (serial). Next: integer slot ids with
  resolved inputs per slot, and pre-encoded records. Laptop number still owed (owner step).
- 5 % case: steady ~0.33 s per batch, 40,000 visits and 10,001 records per tick (worst case
  400,000), so work follows the changes (last_phases_ns in the JSON). p99 0.64 s (first ticks).
- Restart 20,000 points 0.70 s (target 60 s), byte-identical continuation; 30-day month passes
  (peak checkpoint 2.2 MB of 15 MB); hundred-kills crash test passes.
Equivalence: tests/exception.rs rebuilds every rule's result at every second as last value,
from the start and from each checkpoint (30/60/90/120 s), and matches
fixtures/exception.expected recorded from main's engine line for line (8 rules: value, flag
with action, window mean, early-act window flag; repeats, 5 % change, silences, out-of-order,
after-close reading, gap); results sealed 9,060 -> 3,209. 1, 2, 3 and 8 workers seal
identical bytes.
Load and security: over the output bound a tick is refused whole, nothing sealed, state undone
(slot journal), the source sends the same readings in smaller ticks and the bytes equal an
engine that never saw the refused tick (an_over_budget_tick_..., 1 and 4 workers); failed
append rolls back (failed_output_..., advance_retry_...). No new path for hostile input.
Settings: evaluation_workers is policy and a sealed setting; no new constants.
Tutorial: nothing to try; nothing outside this crate runs the engine yet.
tools/affected.py: fmt ok, clippy ok, architecture ok, tests ok; "AFFECTED RUN PASSED: base
origin/main, 1 crates". Problems: target not met (above); STATE_FORMAT 2 -> 3 (old checkpoints
take the bounded rebuild path).

Follow-up (owner: "integer slot ids and pre-encoded records, to reach 250 ms"), measured here:
- Floor, no evaluation at all: `seal_floor_for_one_second_of_the_load_case` builds and seals
  200,000 results of the load case's real shape: build 0.15 s, seal 0.20-0.22 s (419 stored
  bytes each, one hash chain). The worst case (every point changes every second) cannot meet
  250 ms while each result is its own envelope; no evaluator change gets under this floor.
- Pre-encoding records on the workers (kyubi-core `seal_encoded`) was built and measured: 6
  batches took 19.5 s against 12.7 s, because allocation and page faults (~100,000 a tick,
  ~400 MB of fresh memory) scale ~2x on 4 workers with this allocator, not 4x. Reverted.
- Removing the per-result copy and the per-seal record clone: 13.6 s against 13.0 s, noise.
  Reverted; integer slot ids not started, as they only cut evaluation, which is not the floor.
- What would change the floor is the owner's: what the worst case must seal per second
  (rules x points x changes), a record or chain format change (frozen, 1A0), the allocator
  of the binary, or the target hardware. The 5 % case is ~0.33 s now.

## Round 2 Result (CQRS read side)
Changed: kyubi-rules-engine only (world, history, runtime, model) and its tests.
Built: each plan has a read table per context (graph) version, built when the plan is
indexed: a row per thing, a column per input, each cell the resolved point (shared per
channel across the version's tables) and its channel number. Channel histories are stored by
number (names only at the edges). A visit gets its row once (by position in the tick pass)
and reads cells by position; lineage, samples and boundaries use channel numbers. Tables are
derived and memory-only (rebuilt from the graph; never checkpointed), immutable once built
and added whole beside the old version (the CLR Arc swap); results carry the version as
their `context` as_of. Also: a sealed result moves into the output instead of being copied;
the engine's head is id + hash, not a cloned record; output sized from the last tick.
Measured, this box, 2,000 x 100, 4 workers, 100 batches:
- Worst case: p99 1.70 s (round 1: 1.93 s); mean evaluate 746 ms (1,040), encode 436 ms
  (472), inputs 18, retain 20, rebuild 0; resident peak 1.31 GB (1.61 GB).
- 5 % case: p99 0.48 s (0.64), steady ~0.30 s; 40,000 slots and 10,001 records a tick.
- Large graph change: 2,000 things running, a version with 20,000 more arrives (100 rules
  over 10 kinds): rebuild 0.76 s for 100 tables / 220,000 rows inside that tick
  (`rebuild_after_a_new_site_of_things`, phase `rebuild`).
- Restart 20,000 points 0.67 s, byte-identical; 30-day month passes; crash test passes.
Proof: fixtures/exception.expected unchanged and matched (from start and each checkpoint);
`a_graph_change_under_load_never_mixes_versions` (new version mid-tick, 4 workers): every
result's value comes from the channels of the version it names, and equals the serial bytes.
Not done: slot state is still found by name per rule (a map per rule, not per slot); the
seal floor (0.20 s here) is unchanged, so 250 ms for the worst case is still out of reach.
Laptop number still owed (owner step).

## Round 3 Result (slot state in the read side)
Changed: kyubi-rules-engine only (runtime, runtime/slots, checkpoint, recovery, world) and its
bounds test. Built: each rule's slot state is a row vector (a row per thing, the slot's fields
in the row, its sleep state beside it); names are only an edge index into the rows (records,
checkpoints, restore). The undo journal is per rule, by row number (no names). Derived,
memory-only lookups turn names into numbers once: per plan its members as slot rows (and
read-table rows, by position), per channel number the slots a reading wakes, in plan order.
One lane executor per rule serves the serial, parallel tick and batched reading passes;
slots that stay asleep (a tick before their due time, or a reading that repeats their held
value) are settled while the pass is built, so they cost no visit. A slot whose windows all
closed may also sleep when every input is known and it has no open health state (its next
visit's availability check is then provably a no-op), so the second batch no longer visits
every slot. Retention builds its sets on borrowed log names.
Measured, this box, 2,000 x 100, 4 workers, 100 batches:
- 5 % case: p99 0.133 s (round 2: 0.48 s), p50 0.109 s; per batch 20,000 visits and 10,001
  records; mean phases evaluate 62 ms, encode 20, inputs 12, retain 12. First batch (every
  point new, plus building the read tables) 2.3 s; second 0.11 s.
- Worst case (stress test): p99 1.38 s (round 2: 1.70 s), every result sealed, nothing lost.
- Rebuild after a new site of things: 0.73 s; restart 20,000 points 0.62 s, byte-identical;
  30-day month passes; crash test passes. Resident peak 1.48 GB.
Proof: fixtures/exception.expected unchanged and matched (from the start and from each
checkpoint); 1, 2, 3 and 8 workers seal identical bytes; the swap test passes; the
over-budget refusal rolls back exactly with the per-rule journal. Target (5 % case p99 at or
under 250 ms) is met here; the laptop number, the reference, is still the owner's step (the
laptop was 2-3x slower than this box in round 1).

## Reviewer, laptop (2026-11-19, Windows 16 GB, release, the reference)
- 5 % case: p50 0.227 s (meets 0.25 s), p99 0.824 s (misses); p99 phases evaluate 576 ms,
  encode 176 ms, inputs 40 ms. First batch 5.99 s (every slot counts as changed at start).
- Worst case p99 4.46 s (main this afternoon: 29.0 s). Restart 20,000 points 2.6 s,
  byte-identical; 30-day month passes; affected run passed.
Merged for the gain (no regression, equivalence proven). Target open: p99 and the first batch
on the laptop; next round from the p99 phases, not guessed.
