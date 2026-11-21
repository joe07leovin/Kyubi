# Rules runtime host
Status: BUILT, waiting for review (joins after core-split and rules-api) (known hole on main, "Rules runtime host", 2026-11-21; requested by the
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
Built on main-work/rules-runtime.

- Site model (crates/kyubi-role-rules/src/runtime/model.rs): the engine's `Model` from the
  pack's projection (thing name and kind fields, member points with measure, sort and unit,
  relation paths as Ask writes them); tested on the shipped common pack's projection.
- Plans and settings (runtime/plans.rs, rules-runtime.toml): a generated binding per rule to
  this site; the engine's bounds as data, a site file beside the configuration overrides them.
- Approval reaches the engine in-stream: sending or restoring a version also seals its
  RuleDefinition (and the first time a BindingDefinition) in the definitions log, which the
  engine reads as an input beside the raw log. Pause and resume are RuleRunState records the
  engine now reads too (kyubi-rules-engine: a `paused` set, skipped like a blocked rule, kept
  in the checkpoint with `serde(default)`; tests/pause.rs). A version that cannot run here is
  not approved (review says InvalidRequest; the reason is logged).
- Host (runtime/host.rs): a service of `run` on its own thread and runtime (the engine's log
  writer is not shared between threads); ticks at `tick_interval`, positions up to each log's
  head within the engine's input budget (a backlog is read in steps), seals into `rules/`
  beside the state store, recovers a partial tail on start.
- Live state (runtime/live.rs): firing, since, the When card's met / not met (met for m of n)
  and Do done from the rules log's tail; an engine refusal shows on this site's fit as "can't
  run yet" with its reason; a draft's would_have_fired from the engine's derived-time replay
  over the most recent raw readings, never written live, remembered per draft and raw head.
- Engine: `this.name`, `this.kind` and `this.id` are names every model answers (Ask's rules
  scope named things with `this.name`; the engine refused them before).
- Web: the "no result yet" line now says the runtime has not reported, not that Kyubi does not
  run rules. Tutorial: docs/tutorials/034-rules-run.md.

What breaks, each with its test:
- a rule that does not check against this site: refused with its reason, the others run
  (plans tests); refused at approval (book);
- paused: not evaluated, resume: evaluated again, replay agrees (tests/pause.rs; host test);
- restart: the rules log's tail is recovered, nothing sealed twice (host test);
- the live rules log is never written by a draft replay (host test);
- bad site settings: refused with the file and reason (settings test).

Decisions taken without asking (the safer option each time):
1. Approvals reach the engine as RuleDefinition/BindingDefinition records in the definitions
   log, not by rebuilding the engine: the engine already reads definitions in-stream, so live
   and replay agree. Pause needed the engine to read RuleRunState (a small, checkpointed set).
2. The binding is generated: site = the edge id spelled as a rules site, one value
   (`binding.site`); a site whose edge id cannot be spelled so does not start the runtime and
   says why.
3. Shipped bounds suit a plant: 100 instances per rule, 1 reading a second per input (the
   engine refused 1000 at 10/s for its state budget); per-input rates are a settings key.
4. Live state reads only the rules log's most recent records (`[reads] live_tail_records`,
   20 000 shipped); a rule with no result there shows nothing now. A draft is replayed over
   at most the raw log's most recent `replay_records` (100 000) within `replay_days`, so the
   days shown can be fewer than asked. The read page (`page_records`) is a setting too, and
   the book reads documents to the engine's `expression_depth` (reviewer: no hard-coded
   limits, rule 13).
5. "Since" is the time of the first result that said true (the tick after the reading), the
   sealed fact, not the reading's time.
6. The first tick reads the raw log from its start in bounded steps; a site with a long
   history catches up at the engine's input budget per tick.
7. Notifications are sealed (incidents, action requests) but not delivered; delivery is the
   outputs' job and stays a known hole.
