# Learning engine: normal ranges, relation curves, small trained models, approval
Status: BUILT (owner-approved via reviewer 2026-11-21; known-holes "Learning engine" steps 1-4)

Branch: main-work/learning-engine, from main-work/maths-engine. Never push to main.

## Why
docs/designs/learning.md: readings plus the plant's own answers become facts rules and people
use. Nothing learns today; the v27 Learning and Teach screens (docs/designs/v27/learning.html,
teach.html) have no engine behind them.

## Covers / does not cover
Covers, CPU only, constant memory per item, limits in settings:
1. Normal range per operating state: per signal and state (the state from a state signal in the
   pack), running mean, spread, lowest and highest; a reading is inside or outside its state's
   band (k spreads, a setting) after a warm-up.
2. Relation curves (e.g. pump flow vs speed): power sums of x and y, a straight-line and a
   quadratic fit, each with its R²; the quadratic is kept only when it explains clearly more
   (a setting); a binned mean over x for the screen.
3. Small trainable models: linear, logistic and a one-hidden-layer net (a few thousand
   parameters at most, a setting), trained by plain gradient steps with a fixed seed on a
   bounded window of readings; each result a model version (weights, biases, data window,
   settings digest, scores on held-out data) and every training run recorded (start, end,
   samples, epochs, first and last loss).
4. Approval: a model version is used by rules only once a person approved it through the same
   review and apply path rules use (front door review → digest → apply); before that `use`
   is refused.
Model kinds are packs (config/learning/*.toml: kind, inputs in ontology words, state, target,
settings). Shaped for the engine bus: subscribes to readings (the shared follower's `Feed`),
own state plus checkpoint (the last record; rebuilt from the log), results as named record kinds
owned by the learning crate (open records, as the maths engine), a Look read side, a declared
budget; no dependency on R1's code.
Screens: Learning (list of learned items with their state, the picked one's inputs, checks,
versions, what it produces) and Teach (the ways in as cards: packs here, the rest marked not in
this version).
Not here: ONNX runtime, trees, labels from work orders, cross-site models (step 5), Ask
proposing a setup, bring-your-own models.

## Build on
kyubi-profiler's shared follower and `number()`, the open-records `KindOwner` pattern
(kyubi-profiler maths), the screens' read-side thread (front_door_reads), the front door's
review/apply phases as the rules use them, the engine API and web Decisions screen.

## Build (each step pushed)
1. New crate kyubi-learning: packs, normal ranges per state; tests with a two-state machine.
2. Relation curves; tests with a linear and a curved relation.
3. Trainers and model versions with training runs; a model learns a known function.
4. Approval through review/apply; `use` refused before it; Look `learning`, Decisions list
   learning items waiting.
5. Screens Learning and Teach, screenshots light/dark at 1280x720 and 1366x768, Vitest and the
   Cypress gate; tutorial; load measured in release; Result.

## What breaks (rules 14)
Noise and short data never train a version that claims a good score (held-out scoring);
a flood of readings costs a fixed amount each; memory per item fixed and accounted; a pack that
fails its checks is left out with its reason; an unapproved model is never used.

## Don't
Touch kyubi-core or the contract crates; a second follower, review path or settings store;
write to the plant.

## Check
`python3 tools/affected.py`; crate tests; load example; Vitest; Cypress gate; tutorial.

## Decisions taken as the safer option
- Results are sealed in a site **learning log** (a derived log in a folder `learning` beside the
  state store), not the definitions log: the kinds table lets the definitions log take only the
  kinds it names, and adding the learning kinds there is core work. The derived log takes named
  kinds; kyubi-base's definitions log code is shared for it (same writer, one at a time).
- Only versions, training runs and decisions are sealed. Ranges and curves are a read side,
  worked out again from the raw log at start (as every read side here).
- Approval is not barred for the person who asked for the training: a training run records no
  person (it is the engine's), so "not your own" has nothing to compare with. Every decision
  carries who and when.
- Pack folder: beside the configuration, then beside the program, then the repository.
- Bindings from the prepared mapping (signal property, else the signal's word); the engine
  starts again from the logs when the mapping is prepared again.
- No ONNX, trees or cross-site models (step 5 of the known hole); the Teach regions for Ask,
  templates and bring-your-own stay, marked not in this version.
- If sealing fails after a training, the version stays in memory until the next start (it is
  not in the log, so it is gone after a restart and was never approved).

Design questions (kyubi-ui-design): v27 shows "Retrain now / Pause", automatic retraining, "Finds
21 of 23" against answers and "Produces → Ontology". Built: one Train now (no schedule exists),
the held-out score instead of answer counts (no answers are linked yet), and Produces kept as a
region not in this version (rules do not read models yet). Range and curve items are "in use"
once they have readings: they need no approval because they decide nothing alone. One new part,
RelationChart, added to the components inventory first.

## Result

| Step | Commit | What |
|---|---|---|
| 1 | 8d539228 | kyubi-learning: packs as data, normal range per operating state |
| 2 | a060a028 | relation curves: straight line or quadratic with R², bins that double their span |
| 3 | 2ad7e6a6 | linear, logistic, one-hidden-layer net; versions and training runs as named kinds |
| 4 | 51f486cf | approval through front door review/apply; Look `learning`; sealed learning log |
| 5 | 568a5523 | Learning, Teach, Decisions › Learning; Vitest; Cypress gate step; 20 screenshots |
| 5 | (this) | load example, tutorial 039 (038 is the maths lane's) |

| Check | Result |
|---|---|
| kyubi-learning tests | two-state ranges (0 and 50), linear (slope 2, intercept 1) and curved (c 3) relations, a model learns 3a − 2b + 5, logistic and net learn known functions, refused before approval, rebuilt from the log, refused version never used |
| kyubi-role-screen | train refused on a range pack; train → version (fit > 0.99) → refused until approved → approve via review/apply → used; stale view Conflict; restart brings version and decision back |
| Web | Vitest 192 passed; lint clean; contract samples decoded |
| Load (release, cloud builder) | about 6 M readings/s per pack (153–169 ns); about 280 KB per pack; training on 5,000 samples 33 ms linear, 38 ms logistic, 381 ms net |
| Not covered | rules reading a model (`usable` exists; the rules language has no model call yet); Cypress binary missing here, step written |

| Affected run (head db3c3519, 1471 s) | Result |
|---|---|
| Scope | 91 changed files, 89 crates |
| fmt, clippy, architecture | ok |
| tests | only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
| web | build, lint, Vitest 192 passed; only the Cypress binary missing |
| Fixed before it (db3c3519) | the range/curve training refusal compared old snake_case kind words after the view moved to the packs' kebab-case; it now uses the kinds' own words |

