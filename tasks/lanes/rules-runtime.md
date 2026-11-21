# Rules runtime host
Status: BUILDING (known hole on main, "Rules runtime host", 2026-11-21; requested by the
reviewer on the owner's behalf, 2026-11-21)

Branch: main-work/rules-runtime, from main-work/rules-api (it needs the rule book). Never push
to main. It joins main after main-work/core-split and main-work/rules-api.
Prompt: `Read rules.md, tasks/known-holes.md (Rules runtime host) and
tasks/lanes/rules-runtime.md on branch main-work/rules-runtime, then build it.`

## Goal
Approved, running rules run. The host loads the rule book's running versions (not paused, not
drafts) into kyubi-rules-engine, feeds it the site's sealed readings, seals results and
notifications in the site's rules log, and replays a draft over past data so the Rules screen
can show "would have fired". Firing and each card's value now come from the sealed results.

## Covers / does not cover
Covers:
- the host as a service of the rules role (`run` starts it beside collection);
- a site model for the engine built from the site's schema pack projection (kinds, names,
  parts, confirmed points), never engine vocabulary;
- a binding per rule for this site, generated (no binding authoring yet);
- the rules log beside the state store; recovery of a partial tail on start;
- the Rules screen's `firing`, cards' `now` and `would_have_fired` from sealed evidence.

Does not cover:
- actions to the plant (writes go through write approval; a rule only flags and notifies);
- notification delivery to people or outputs (results and incidents are sealed; delivery is
  the outputs' job);
- cross-site rules, alarms and expectations (not in this version of the language);
- kyubi-core and the contract crates (not touched until the core split lands; a new record kind
  goes into kyubi-rules-contract only if one is needed).

## Build
1. Site model: `Model` for the engine from the captured context snapshot and the pack's
   projection: instances of a kind are the things whose projected kind is that kind; a path
   step is a relation (part) then a name or kind; a point is a confirmed member with the
   measure and sort asked for, its channel and unit.
2. Plans: for each running, not paused version in the book, the canonical rule and a generated
   binding (site = this site), checked by `Plan::check`; a rule that does not check is reported
   as not running with its reason, never silently skipped.
3. Host: a service of the rules role. Tick every `interval` from the settings; capture positions
   of the raw log; `advance` seals into `rules/` beside the state store; `recover` on start; the
   plan set is rebuilt when the book's head changes.
4. Look: `firing` and cards' `now` from the latest sealed results; `would_have_fired` for a draft
   from `replay_derived` over the last days of the raw log, bounded, never written to the live
   rules log.
5. Tutorial (rule 12): approve a rule, watch it fire on the demo plant, see what a draft would
   have done.

## What breaks (rule 14), each with its test
- A rule that does not check against this site: not run, its reason shown; the others run.
- A paused rule: not evaluated; resume: evaluated from the next tick.
- Restart mid-append: the tail is recovered once, never sealed twice.
- A draft replay over more data than its budget: refused with the reason, nothing written.
- The live rules log is never written by a draft replay.

## Result
(builder fills in)
