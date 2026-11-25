# State statistics: any asset with a state signal; pump is the first example pack
Status: BUILT (review pending)

Branch: main-work/pump-stats, from main. Never push to main.

## Why
Milestone 2 (owner-approved; owner's naming: generic state statistics, not pump statistics). For
any asset with a state signal (a pump, a conveyor, a fan), per hour: counts of entries into a
state, time in each state, shares of time recomputed from their parts, and cross-checks against
a feedback signal. The first example pack is a pump: per pump, per hour, how often it started, how long it ran and
stood in fault, its duty cycle and how many faults it had, plus a flag when the run-confirm
signal disagrees with the status. The figures must reach the customer's own systems (Influx,
SQL, REST) like any other data, and no pump knowledge may live in code.

## Covers / does not cover
Covers: the pump as the first example pack (`config/formulas/pump.toml`) run by the existing formula engine
(kyubi-formula over kyubi-expr, no new evaluator): starts, run minutes, fault minutes, duty cycle,
fault count, run-confirm mismatch, and a group duty cycle recomputed from its parts. State
meanings come from the model: the pack names the meanings it needs (stopped, running, fault);
each pump's binding carries the model's raw value to meaning map, so a site whose controller
writes 4 for fault needs no pack change. A yes/no formula seals 1 or 0. Formula results sealed
in their own derived log and delivered to the outputs the site lists, through the existing
delivery host (positions, retries, set-aside), generically for every formula pack.
Not here: a pump screen; a shift calendar; reading meanings from anything but the binding the
model writes; delivering formula results to outputs not listed for them.

## Build on
kyubi-formula (packs, bindings, windows, late data, checkpoint, gaps with reasons) and its
expression functions `transitions`, `time_in`, `count_of`; the named record kind
`FormulaResult`; the WAL writer and a `Derived` log as the health records use; the Kokonoe
delivery host (`run_kokonoe::Pinned`) as the rules log's outputs use it.

## Build (each step pushed)
1. Brief.
2. Engine, generic: inputs whose meanings come from the model (`meanings = [...]` in a pack,
   `Source::Meanings` in a binding, checked against the pack's names, bounded by a setting);
   yes/no results seal 1 or 0.
3. Pack: `pump.toml`, hourly, tolerance for the cross-check a bound value (settings, not code).
4. Stream: formula results sealed in `<state>/formulas` (a `Derived` log) by the engine's
   follower; outputs listed in `formula-outputs.toml` receive them through the delivery host.
5. Tests (rules 14): gaps, late data, out of order, restart without double count, 10 000 pumps
   (time and memory bounds written in the test), hostile pack and binding input.
6. Tutorial 049, Result.

## What breaks (rules 14)
- A status value with no meaning in the model: the window is a gap naming the value and record.
- A gap in the status: the window is a gap ("status has a sealed gap in the window").
- Late or out-of-order readings: the window they fall in is recomputed and sealed again as a new
  revision only if its figure changed; older than kept is counted, never applied.
- Restart: results are rebuilt from the log from the checkpoint; a window already sealed with the
  same figure seals nothing again.
- 10 000 pumps: a reading costs a push and a mark; evaluation once per pump per hour.
- Hostile pack or binding: refused at load with the reason, nothing runs.

## Settings, not code
`config/formula.toml` (`max_meanings` added); the pack's windows and expressions; the cross-check
tolerance as each pump's bound value; which outputs receive formula results.

## Don't
Touch kyubi-core or the contract crates. A second evaluator. Name a pump or a KPI in code.

## Check
fmt, clippy, architecture, kyubi-formula and kyubi-collector tests, tutorial followed.

## Decisions taken as the safer option
- A run-confirm cross-check compares totals within a tolerance (the expression language has no
  "both at once" integral); a flag is 1 when they differ by more than it, a gap without a confirm
  binding.
- A group duty cycle is the sum of run time over the sum of window time, never a mean of
  percentages.

## Result

| Step | Commit | What |
|---|---|---|
| brief | b971821b | this file |
| 2 | 36d96c9f | meanings from the model per binding (`Source::Meanings`, `meanings = [...]`), yes/no seals 1/0, `remember` after restart |
| 3, 5 | 2c6fa1bf | `config/formulas/pump.toml`; tests: figures, other site's codes, no feedback, group duty, gaps, late, out of order, restart, 10 000 pumps (< 120 s, cap at 10 000 instances), hostile packs and bindings |
| 4 | 1c7420f0 | `FormulaEngine` on the rules host's bus, results in `formulas/results` (Derived log), outputs in `formula-outputs.toml` via `Pinned::only` |
| 6 | a3f5cfc5 | tutorial 049 |
| rename | (this) | state statistics wording; a second example (conveyor: idle, running, down; availability from its parts) in tests |

| Check | Result |
|---|---|
| kyubi-formula | 22 passed (incl. the conveyor pack on the same engine) (10 000 pumps, 70 000 readings, 60 000 results in the debug run) |
| kyubi-role-rules | all passed (bindings read, refusals) |
| workspace clippy, architecture | clean; 55 passed |
| Not run | `affected.py` (under 6 GB free); a real output adapter delivering `FormulaResult` (how each package encodes the named kind is untested); bindings written by the model (written by hand today) |
