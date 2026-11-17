# Rules engine, piece 1A1: the evaluator
Status: BRIEF (owner approved 2026-11-17)

Branch: main-work/rules-engine-1a1, from main-work/rules-engine (piece 1A0, under review).
Merge main-work/rules-engine into this branch whenever it moves (the 1A0 review may still
change bytes there); merge origin/main too. One commit per part. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-engine-1a1.md on branch main-work/rules-engine-1a1, then build piece 1A1.`

## Brief
Goal: WANT 2b. Build piece 1A1 of docs/designs/rules-engine.md (section 16, row 1A1): the
evaluator, in the new crate kyubi-rules-engine, on the contracts 1A0 froze. The page is the
design; where this brief and the page differ, the page wins; say so in Result.
Covers: three-valued logic (4.4); sample-and-hold with quality, hold_up_to and gaps (4.3);
event time incl. backfill (4.1); ticks sealed by the engine in the rules log and merged by
position (4.2); windows, closing, provisional and final, sealing only on change (4.5, 4.6);
late data and RuleSkip; as of event time (4.7: settings, rules pack, context snapshot); units
and conversion (4.12); counters (4.10, with the reserved `counter` key accepted now);
held(); triggers on_change (with deadband), on_rise, on_fall, every, hysteresis; for_each
and across (3); chained inputs `of: { result, instance }`; the core functions of section 5
rows Value, Window, Time-weighted, States, Counters, Change; result, incident and action keys
exactly as 4.8; incidents per the section 6 table for `flag` and `event`; ActionRequest sealed
as an intent, never sent; RuleHealth; checkpoints and the one restart rule (4.9); replay that
never writes the rules log; the expression evaluator for the bounded expressions 1A0 froze;
every 1A1 item in section 18.
Does not cover: delivery of the rules log to destinations, example A end to end, OEE, the
text view, the 20,000 x 1,000 load test, the tutorial (all 1A2); alarms, calendars, batches,
sequences, statistics (1B); lookups (1C); sending actions (2); signing and Git (3); Nexo (4).
Build on: kyubi-core rules records and keys (1A0), kyubi-rules-lang (schemas, canonical form,
checker, rules pack), the raw log reader and bookmark (as a destination reads), ContextSnapshot
records, the injected clock, tools/stress.
What breaks (each needs a test; a scenario test drives sealed records through the engine and
compares the rules log with an expected file):
- logic: every truth table of and/or/not/xor/at least N over true/false/unknown; complete vs
  incomplete; nothing fires on unknown.
- time: a reading late inside and outside late_up_to; a backfill filling a gap; source time
  missing or skewed; an input stale past hold_up_to; held() across a gap stays unknown, never
  resets; empty windows; settings changed mid-window and sealed "effective yesterday".
- identity: same inputs give the same keys on two machines; an edit gives new result keys and
  keeps the open incident and its key; a draft in replay shares nothing with live.
- crash: kill the engine at random points 100 times (between result and incident, between
  incident and action, mid-checkpoint): every record exactly once; restart within the target
  of 4.9 at 20,000 points.
- determinism: live, replay and restart produce byte-identical rules logs.
- state: a month of 1 s ticks for 1,000 instances stays inside the state budget; a rule over
  budget is refused at check.
- hostile: deep or huge expressions, division by zero, NaN, unit mismatch, a cycle through
  chained rules: refused at check or sealed as unknown, never a panic.
- load: report lag p99 at 2,000 points x 100 rules on the laptop-sized run (the full 20,000 x
  1,000 is 1A2).
Code rules: typed errors that keep their causes; `#[expect(..., reason)]` not `allow`; Debug
on public types; `# Errors` and `# Panics` docs; no blocking work on async workers; one
injected clock (rules never read the wall clock); no glob or foreign re-exports; every limit
named and explained; no kind, vendor or tag names in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage
refuses); the scenario tests; the crash test.

## Result
