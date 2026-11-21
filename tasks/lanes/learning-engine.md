# Learning engine: normal ranges, relation curves, small trained models, approval
Status: BRIEF (owner-approved via reviewer 2026-11-21; known-holes "Learning engine" steps 1-4)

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

## Result
