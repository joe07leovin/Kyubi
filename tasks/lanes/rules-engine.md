# Rules engine, piece 1A: the frozen core
Status: BRIEF (on hold: do not start until the owner has approved docs/designs/rules-engine.md)

Branch: main-work/rules-engine, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-engine.md, then build piece 1A.`

## Brief
Goal: WANT 2b. Build piece 1A of the rules engine exactly as specified in
docs/designs/rules-engine.md (specification v1). That page is the design; this brief only
says what 1A covers and how it is checked. Where this brief and the page differ, the page wins;
say so in Result instead of choosing silently.
Covers (spec section 16, row 1A): rule and binding schemas (2.1, 2.2) with tests beside rules
(2.4) and the text view round-trip (2.5); selectors, for_each and across, in-site paths (3);
every semantic in section 4 (event time, sealed ticks, sample-and-hold with quality and gaps,
three-valued logic, window closing, provisional and final, late data and skips, as of event
time, identity, checkpoints, counters, units pack, determinism); the record kinds and lineage of
section 8; the plant derived log and second bookmarks for destinations (9); the core functions
of section 5 (value, window, time-weighted, states, counters, change); triggers on change,
rise, fall, held_for, every, hysteresis; replay; example A sealing its action request (not
carried out); OEE per ISO 22400 as a shipped rule.
Does not cover: 1B (sequences, N within, absence, calendars, shifts, batch windows,
statistics, the ISA-18.2 state model), 1C (business lookups, the rest of the starter pack),
pieces 2 to 5. Their keys are in the schema and refused with "not in this version".
Build on: kyubi-core records and logs (record.rs, log.rs, gap.rs, reading.rs, ports.rs), the
context resolver and ContextSnapshot records, the egress host and its bookmark, the stress tool.
What breaks (each needs a test or a stress case):
- load: 20,000 points, 1,000 rules at the spec's targets; lag p99 reported against 250 ms.
- crash: the engine killed many times: every result and action request exactly once; restart
  from checkpoint within the stated time.
- data: late inside and outside the lateness limit; a gap inside a window; Bad and Uncertain
  quality; a stale input past hold_up_to; source time missing or skewed; a counter rolling over
  and resetting; DST change days.
- model: a thing mapped mid-run joins without a re-plan; a settings change mid-window applies
  from its effective time; replay over a period with both gives what live gave.
- hostile: unknown keys, YAML traps, cycles, huge expressions, unknown names and units, a rule
  over its state budget: refused at check with the cause.
- example A: every condition alone false gives nothing; a blip shorter than the hold gives
  nothing; low output gives exactly one sealed request, on the final result, also after a crash.
- a month: state bounded per instance.
Code rules: as in tasks/lanes/nexo-link.md (typed errors with causes, #[expect] with reasons,
Debug, # Errors docs, no blocking on async workers, one injected clock, one public path).
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage refuses);
the shipped rules' own tests; a tutorial docs/tutorials/rules-engine.md on a simulator.

## Result
