# Formula engine: any KPI as a data formula
Status: BUILT (reviewer 2026-11-22, known hole 15)

Branch: main-work/formula-engine, from main. Never push to main.

## Why
Owner 2026-11-22: "not OEE-specific; any formula, OEE, OTIF, anything". Today a KPI can only be
written as a rule, and rules give a true/false verdict, not a figure per machine, line or site
and per shift. A customer who wants a new KPI needs code. Nothing seals KPI results, so rules,
charts and other sites cannot cite them.

## Covers / does not cover
Covers: KPIs as formulas in data packs (`config/formulas/*.toml`); four example packs (OEE with
its availability, performance and quality; OTIF from business records; MTBF; energy per unit);
formulas over measures (readings), events (state channels) and business records (a numeric or
yes/no field of a business observation); per instance (a machine, a line, a site: an instance
is a name, its bound inputs and its members; the engine knows no level names) and per window
(fixed windows per formula); results of one named record kind; a late reading or backfill
reopens only the windows and the formulas it touches, and a changed result is sealed again as a
new revision; a division by zero, a missing or gapped input gives a gap with its reason, never a
number; the Look (latest result per formula and instance, and the open window's running
figure), a declared budget and a checkpoint; no KPI name in code (architecture test).
Shaped for the engine bus as the maths engine: fed sealed records one by one (`Feed`), own
state rebuilt from the log, results taken by whoever seals them.
Not here: sealing the results in a log and showing them in rules, charts, schemas and
cross-site rules (that is the bus's wiring, R1: the results are a named kind so each can read
them); adding a formula by Ask with approval (Ask proposes a pack file; the approval screen is
later); shift calendars in local time (windows are fixed lengths from a UTC offset).

## Build on
The rules engine's bounded expression evaluator (`kyubi_rules_lang::expression::parse`,
`kyubi_rules_engine::evaluate::{check, evaluate, View}`: units, time-weighted and windowed
functions, sets over members, cost budget) and its bounded sample-and-hold `History` (gaps,
backfill, hold, retention); the rules unit catalogue (`rules-packs/default/pack.json`), which a
formula pack may extend with its own units; the shared follower `kyubi_profiler::read::Feed`;
named record kinds with `owners()` as the maths engine; business observations
(`kyubi_business`) for records.

## Build (each step pushed)
1. Packs: `kyubi-formula` crate; pack file (edition, units, formulas: id, title, unit, window,
   offset, expression, inputs with a unit or a state list); validation: every expression parsed
   and type-checked against its inputs, other formulas and the units; cycles and unknown names
   refused; limits from `config/formula.toml`. Example packs.
2. Engine: bindings (instance -> input -> channel, fixed value or business field; members);
   `Feed` keeps the input histories, marks only the formulas and windows a record touches,
   closes windows on event time, evaluates in dependency order, diagnoses a gap's reason;
   `FormulaRecord` named kind; take, look, budget, checkpoint, health.
3. Late data: a reading or backfill into a closed window still kept recomputes that window and
   what depends on it; an unchanged result seals nothing, a changed one a new revision; older
   than kept is counted, never applied.
4. Architecture test: no formula id of a shipped pack appears in any crate's production code.
5. Tests, load example, tutorial 042, Result.

## What breaks (rules 14)
- Flood of readings: a reading costs one history push and a few marks; evaluation happens once
  per window close per touched instance, bounded by the expression cost budget.
- Hostile pack: oversized, deep, unknown names, unit mismatch, a cycle, a self-reference: refused
  at load with the reason; nothing runs.
- Rubbish input: a non-number, a bad-quality reading, a gap: the result is a gap with its reason.
- Growth: histories per input, instances, bindings, open windows and pending results are capped
  in settings; beyond a cap it is counted in health and said in the Look, never silent.

## Settings, not code
`config/formula.toml`: pack and expression size, depth and cost, instances, bindings, samples
per input, windows kept for late data, settle time, hold time, pending results. KPIs, units and
windows are pack data.

## Don't
Touch kyubi-core or the contract crates. A second expression parser, evaluator or history.
Build the bus. Name a KPI in code.

## Check
`python3 tools/affected.py`; crate tests (OEE, OTIF, MTBF, energy per unit from simulated
readings and records; gaps with reasons; late data; refusals); load example; tutorial 042.

## Decisions taken as the safer option
- Reuse the rules evaluator rather than a new language: one expression language for rules and
  KPIs, already bounded (no loops, no I/O, cost budget) and unit-checked.
- A window is sealed only once it has closed (event time past its end plus the settle time);
  the running figure is in the Look only, marked provisional.
- A result that cannot be computed is a gap with its reason (division by zero, input missing,
  gap in an input), never zero.
- If the pending results queue is full, the window stays pending and is retried; nothing is
  dropped while its readings are still kept.

## Result

| Step | Commit | What |
|---|---|---|
| brief | cfd4c8c6 | this file |
| 1-3 | 6e07edd4 | kyubi-formula: packs checked with the rules evaluator (units, cycles, windows); bindings (channel, fixed, business field); only touched windows evaluated; gaps with reasons; late data as revisions; `FormulaRecord`; Look, budget, checkpoint, health. Rules engine: `history::project`/`History::admit`, `references` public (no second copy) |
| 4 | e7267012 | architecture test `no_kpi_is_named_in_code` (proved by planting a name); OEE parts named `oee_*` so plain words stay usable |
| 5 | 60d12c7f | examples `shift` (tutorial 042, followed here) and `load` |

| Check | Result |
|---|---|
| kyubi-formula, 11 tests | OEE per machine and line, energy per part, OTIF from business records, MTBF per week; gaps: division by zero, sealed gap, state outside its list, input not read; late reading: only the touched formula and its reader resealed as revision 1, same figure seals nothing, older than kept counted; overflowed input; 20 hostile packs and 6 bad bindings refused with reasons; records seal and read back |
| Load (release, this container) | 1000 machines, 1.46 M readings: 314 k readings/s (3.2 us each); shift close 5001 results in 696 ms (139 us each) |
| Affected run (head 60d12c7f, 96 crates, 1388 s) | fmt, clippy, architecture ok; tests: only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); web not affected |
| Not covered | sealing results in a log and showing them in rules, charts, schemas, other sites (bus wiring, R1); adding a KPI by Ask with approval; shift calendars in local time; a line figure is a gap when one member's is (never a mean of fewer) |

