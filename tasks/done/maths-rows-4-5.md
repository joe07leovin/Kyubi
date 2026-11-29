# Maths engine, rows 4-5: AR poles, conservation balances
Status: BUILT

Branch: main-work/maths-rows-4-5, from main. Never push to main.

## Why
Rows 1-3 (maths-engine.md) say what each reading and each window looks like. Two questions stay
open (known-holes item 13; caas-invention-notes T09 names both as candidates needing agreed
applicability): is a loop or machine losing its damping (a pole drifting toward the unit
circle: oscillation onset, loss of stability), and do the plant's own balances hold (what flows
in leaves or is stored)? Both must be sealed results that rules, screens and the engine bus can
cite, with the sealed range they read.

## Covers / does not cover
Covers, CPU only, constant memory per tag or balance, limits in settings:
4. AR poles: for each tag declared for it (the caller declares, as units and limits), a windowed
   AR fit (least squares, order from settings) over `window` evenly spaced readings; the poles,
   and from the dominant one its damping ratio and natural frequency; a `PoleVerdict` naming the
   window's first and last record when the dominant pole is near (`near_radius`) or on or past
   the unit circle, and once when it is back inside.
5. Conservation: balances declared as data (`in`, `out` and `store` terms over tags, each with a
   scale and the tag's unit), per time window (`window_ms`), aligned by reading time with a
   settle time for late sources: residual = in - out - rate of store; a `BalanceVerdict` naming
   the balance, its tags, the window and its records when the residual is past the tolerance or
   an input is missing (a gap with its reason), and once when it holds again.
Shaped for the engine bus as rows 1-3: fed by `Feed`, results queued for `take`, a Look per tag
or balance, a declared budget; no dependency on R1.
Not here: Laplace-domain identification beyond the AR poles; model relations read from the
context engine (balances are declared as data now; the context engine on the bus proposes them
later, item 11); sealing the results in a log (the bus, R1).

## Build on
`maths::Maths` and its `Feed`, `MathsRecord` named kinds and `owners()`, `MathsSettings` from
config/maths.toml.

## Build (each step pushed)
1. This brief.
2. Row 4: `maths/poles.rs`: a ring of `window` readings per declared tag (at most `max_tags`);
   mean removed; least-squares AR(order) by the normal equations (pivoted elimination); roots of
   the AR polynomial (Durand-Kerner, `root_iterations`); dominant pole radius, damping ratio and
   natural frequency from s = ln(z) / dt. Windows are not fitted, and are counted, when flat,
   unevenly spaced (`max_interval_ratio`), when their level moved (the halves' means differ by
   `level_shift` deviations: a step or a ramp), when a bad reading fell in them, or singular.
   `PoleVerdict` named kind.
3. Row 5: `maths/balance.rs`: `Balances::parse` (validated: names, terms, scales, tolerances,
   units; refused, never a crash); windows by reading time, at most `max_open_windows` per
   balance, closed `settle_ms` after their end; late readings counted, never change a sealed
   verdict; a term without a reading (a store needs two) is a gap naming it; a tag whose mapped
   unit differs from its term's is a gap naming both units. `BalanceVerdict` named kind.
4. Proof: AR(2) with known poles recovered (radius and angle); white noise never flags; a
   damped oscillation whose damping falls to zero flags near then outside; a tank balance holds,
   a leak flags with the right residual, a missing flow is a gap, a late reading is counted;
   load per tag and per balance in release (example), in Result. Tutorial.

## What breaks (rules 14)
- AR assumes the signal is stationary within the window: a step or ramp inside it gives
  meaningless poles. A window whose halves' means differ by `level_shift` deviations is not
  fitted; a drift slower than that is not caught and can pull a pole toward 1 (a near flag on a
  drifting tag is a drift, not an oscillation).
- AR needs even sampling: a report-by-exception source (deadband, on change) is not evenly
  sampled; windows with an interval past `max_interval_ratio` times the mean are not fitted.
- A quantised or flat signal makes the equations singular: not fitted, counted.
- Conservation needs consistent units and aligned clocks: a term's declared unit must match the
  tag's mapped unit (else a gap); source clocks that disagree by more than the window make the
  residual wrong; scales are the declarer's.
- Meters have their own error: the tolerance (absolute and relative) is the declarer's statement
  of it; a residual inside it is "holds", not "proved".
- Flood: one reading costs a ring write (poles) or an accumulator update (balances); a fit costs
  O(window x order + order^3) once per window; memory per tag and balance is fixed.
- Hostile balance file: refused at validation with its reason.

## Settings, not code
`[poles]` and `[balances]` in config/maths.toml: order, window, caps, near radius, interval
ratio, root iterations, level shift; balance caps, open windows, settle time. Balances themselves: data
(config/maths-balances.toml, empty with a commented example).

## Don't
Touch kyubi-core or the contract crates; a second CUSUM or follower; depend on R1.

## Check
`python3 tools/affected.py`; crate tests; load example; tutorial.

## Decisions taken as the safer option
- Least squares (covariance method), not Burg or Yule-Walker: those two always return poles
  inside the unit circle, so they cannot show a loop going unstable.
- Stationarity is judged inside the window (halves' means), not from the CUSUM onsets: the
  CUSUM raises onsets on an oscillation itself, which would leave exactly the windows that
  matter unfitted.
- Report by exception, as rows 1-3: a verdict when the dominant pole is near or outside, and
  once when back inside; the Look shows the last fit of every declared tag.
- Only declared tags are fitted (as units and limits): fitting every tag costs memory without a
  question behind it.
- Balance windows are by reading time, not arrival; a reading for a closed window is counted as
  late and never reopens a sealed verdict.

## Result

| Commit | What |
|---|---|
| da612da0, e3acdadf, 1f490017 | brief; row 4 `PoleVerdict` (least-squares AR, Durand-Kerner roots, damping and natural frequency); row 5 `BalanceVerdict` (balances as data, settle time, gaps with reasons) |
| f16ff8b3 | load example, tutorial 043 |

| Check | Result |
|---|---|
| kyubi-profiler tests | 23 + 13 passed: AR(2) radius 0.9 recovered within 0.03, angle within 0.05; white noise 40 windows, no flag; radius 0.995 near, 1.006 outside (damping < 0), one inside after; flat, uneven and step windows not fitted; tank holds, 3.6 m3/h leak off with residual 0.001 m3/s, missing flow a gap naming it, late reading counted, unit mismatch a gap; hostile balance files refused; both kinds sealed and read back |
| Load (release, this container) | 1,000 pole tags: 363 ns a reading, 2,184 bytes a tag; 200 balances (600 tags): 332 ns a reading, 984 bytes a balance |
| Affected run (head f16ff8b3, 236 s, 12 crates) | fmt, clippy, architecture ok; tests: only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
| Not covered | balances proposed from model relations (context engine on the bus, item 11); sealing in a log (R1 bus); a drift slower than `level_shift` can show as a near pole |

### Follow-up qualification

The settings validator and sealed reader share the bounds in `config/maths-fit-limits.toml`. The balance engine closes eligible windows before consuming a reading that needs a new window. The tests exercise one open slot at rollover, a full set of declared balances receiving unrelated traffic, oversized fit settings and the last representable timestamp. The original load example and tutorial 043 still exercise both rows.
