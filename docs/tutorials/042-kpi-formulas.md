# Any KPI as a formula

A KPI in Kyubi is a line of data, not code: a formula in a pack file, like a spreadsheet
formula in a cell. Kyubi works it out per machine, line or site and per shift (or any window
the formula names), from the sealed readings and business records, and hands out one result per
window to be sealed. The shipped packs in `config/formulas/` are examples: OEE (with its
availability, performance and quality, per machine and per line), on time in full from
delivery records, mean time between failures, and energy per part. Change them or add your own;
no program change is needed.

- A formula is written in the same expression language as rules: `time_in(state, 'running',
  window)`, `delta(total, window)`, `sum(...)`, `mean(over: things, of: oee)` and so on. Units
  are checked when the pack loads: a formula giving seconds cannot be sealed as kWh.
- When a figure cannot be worked out, the result is a gap that says why (`division by zero:
  time_in(state, 'running', window) is 0`, `state has a sealed gap in the window`), never a
  number made up.
- A window is sealed once it has ended (plus the settle time). A reading that arrives late for
  a window still kept changes only that window and what reads it; a changed figure is sealed
  again as a new revision, an unchanged one seals nothing.

## Try it

From the repository root, one simulated shift through the shipped packs:

```sh
cargo run -q -p kyubi-formula --example shift
```

Among its lines:

```text
press-1   oee_availability  0.929 1
press-1   oee_performance   0.855 1
press-1   oee_quality       0.950 1
press-1   oee               75.397 %
press-2   oee_performance   gap: division by zero: time_in(state, 'running', window) is 0
line-1    line_oee          35.185 %
press-1   energy_per_unit   0.250 kWh
```

press-2 stood idle all shift, so its performance is a gap with the reason. The line's OEE is
not the mean of its machines' percentages: it is their good parts' ideal time over their planned
time, summed, so the idle press pulls the line down instead of leaving it blank.

Add your own KPI. Copy the packs and add a file `my-kpis/scrap.toml`:

```sh
cp -r config/formulas my-kpis
cat > my-kpis/scrap.toml <<'TOML'
edition = "my-kpis-1"

[[formula]]
id = "scrap_rate"
title = "Scrap: parts made that were not good"
unit = "%"
window = "8h"
offset = "6h"
expression = "(delta(total, window) - delta(good, window)) / delta(total, window)"
TOML
cargo run -q -p kyubi-formula --example shift -- my-kpis
```

New lines:

```text
press-1   scrap_rate        5.000 %
press-2   scrap_rate        gap: division by zero: delta(total, window) is 0
```

Now misspell `good` as `goods` in the expression and run it again. Nothing runs:

```text
refused: scrap.toml: scrap_rate: expression type mismatch: unknown name goods
```

To measure the cost on your machine: `cargo run -q --release -p kyubi-formula --example load --
1000` (1000 machines, one shift; it prints readings per second and the time to seal the shift).

## How a pack reads

- `[inputs.<name>]`: what a formula reads. `unit` (a number in that unit), or `states` (raw
  value to state name, for `time_in` and `count_of`); `hold` (how long a reading keeps its
  value); `counter = { maximum, reset }` for a counting-up input (`delta` needs it).
- `[[formula]]`: `id`, `title`, `unit` (its results are sealed in it), `window` and `offset`
  (`8h` from `6h`: shifts starting 06:00 UTC), `expression`. Inside it, `window` is its own
  window and `window_length` its length in seconds; `over: things` reads the instance's members.
- `[units.<code>]`: a unit the catalogue lacks (`kWh`, `h`).
- Each machine, line or site binds the inputs to its own channels, fixed values (an ideal cycle
  time) or fields of business records (`/on_time` of delivery records).

## Settings

`config/formula.toml`: pack and expression size, depth and work; formulas, inputs, instances,
members and bindings at most; readings kept per input (`samples_per_input`); closed windows a
late reading may still correct (`windows_kept`); `settle_ms`; `hold_ms`; `source_skew_ms`;
`max_pending`.

## What goes wrong

- **`refused: ...` when the packs load.** The reason names the file and the formula: an unknown
  name, a unit that does not convert, two formulas reading each other, a formula reading
  another with a different window, a name used twice. Nothing of the packs is used.
- **A result is a gap.** Its reason says which input or which division; fix the binding or wait
  for the readings. A gap is sealed like a figure, so the shift is never silently missing.
- **More readings of an input in a window than kept.** The window is a gap naming the input;
  raise `samples_per_input`.
- **A late reading changes nothing.** It is older than `windows_kept` windows: counted, sealed in
  the log as every reading, but too late to correct a figure.

Results are not yet shown on the screens, in rules or on other sites: they are a sealed kind of
their own, ready for that wiring.
