# Lane: site-readings

Branch `main-work/site-readings` from `main-work/site-live`. Owner-approved
docs/designs/site-readings.html: Site › In › Latest readings.

| Part | Done | Proof |
|---|---|---|
| Origin path from the syntax engine | `kyubi_syntax::pattern::separator` learns where a source's names split (from the names, no assumed `/`, `.` or `-`); `parts` splits a name there. Each reading carries `parts`; a confirmed tag carries its model place instead (its resolved context's levels), so once named the grouping is the model's | kyubi-syntax `a_source_s_own_separator…`; role-screen `a_named_tag_sits_at_its_model_place…`; web contract |
| Groups | collapsible headers "path · N signals · all good / k not good"; the path only in the header; a name of one or two parts has no path of its own | ReadingList tests |
| Rows | equipment, signal, value + unit (a source's own JSON value read), the last 10 minutes as a sparkline (trend read side, 30 buckets, 8 signals a question, only the rows on screen), quality as a tint (good / stale N min / bad), time to the second; one line each (Truncate) | |
| Search, By device / Flat | words over the name and meaning; Flat lists whole names | ReadingList tests |
| 500 signals | every page of the source read in turn (at most 2,000 held); only the rows on screen drawn (positions set as CSS variables: no inline styles) | test: 500 signals, fewer than 60 rows drawn; picture |
| Pictures | docs/designs/site-readings.built-{1280x720,1366x768}-{light,dark}.png: 500 Sparkplug-shaped signals with long names, sparklines; layout check clean | tools/screens/shoot.mjs site-readings |

## Decisions

- The engine's model path is written with "/" by the model itself (ResolvedContext); the screen
  never splits a name: it shows the engine's parts.
- The source facts (Now / Plant side / Package) stay above the readings, as the owner asked
  before (plates); the mockup shows the readings panel alone.
- Layout check: text that a scrolling list window clips is not on screen and is not judged.
