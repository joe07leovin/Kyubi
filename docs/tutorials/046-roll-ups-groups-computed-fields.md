# Roll-ups from parts, groups, and figures in the schema

A line's OEE is not the average of its machines' percentages, just as a class's pass rate is not
the average of each pupil's: it is everything that passed over everything that sat. Kyubi now
computes every figure above a machine from its parts, finds a line's machines from what the
model says about them, splits records by a field (OTIF per customer), lets a schema show a
figure at a level, and says why any figure is what it is.

## Try it

From the repository root, one simulated shift (press-1 runs, press-2 stands idle all shift):

```sh
cargo run -q -p kyubi-formula --example shift
```

Among its lines, and at the end:

```text
press-1   oee               75.397 %
line-1    line_oee          35.185 %
why line-1 line_oee:
  good_time of press-1: 19000 s
  good_time of press-2: 0 s
  planned_time of press-1: 25200 s
  planned_time of press-2: 28800 s
```

line-1 lists no machines: it takes every machine whose `work_centre` is `line-1`. Its OEE is the
good parts' ideal time over the planned time, both summed over its machines: (19000 + 0) /
(25200 + 28800) = 35.185 %. The "why" lines are the breakdown behind the figure.

Now try to average a percentage over members. Copy the packs and add a file:

```sh
cp -r config/formulas my-kpis
cat > my-kpis/line.toml <<'TOML'
edition = "my-kpis-1"

[[formula]]
id = "line_quality"
title = "Line quality: the mean of its machines quality"
unit = "%"
window = "8h"
offset = "6h"
expression = "mean(over: things, of: oee_quality)"
TOML
cargo run -q -p kyubi-formula --example shift -- my-kpis
```

It prints:

```text
refused: line.toml: line_quality: averages oee_quality, a ratio, over members; a roll-up is computed from parts: sum each part over the members and divide (sum(over: things, of: part) / sum(over: things, of: whole))
```

Write it from parts instead: a `good_parts` formula (`delta(good, window)`, unit `1`) and a
`made_parts` formula (`delta(total, window)`, unit `1`) per machine, and
`sum(over: things, of: good_parts) / sum(over: things, of: made_parts)` for the line. It loads,
and prints `line-1    line_quality      95.000 %` (press-2 made nothing, so only press-1's parts
count).

## In your settings and packs

- Groups: give a machine `attributes` (`work_centre = "line-1"`) and a group `members_where`
  with the same pair; members are found again whenever a machine is bound.
- Records by a field: a business-record input may carry `filter` (`/customer = "acme"`): only
  those records feed it, so the same OTIF pack gives one figure per customer.
- A schema shows a figure: `[[computed]]` in a schema pack (`id`, `label`, `formula`, `at` a
  level). The shipped ISA-95 schema shows `oee` at each equipment and `line_oee` at each unit.
- Limits in `config/formula.toml`: `max_attributes`, `max_filters`, `explain_items`.

## What goes wrong

- A pack that averages a ratio over members is refused at load, with the line above; nothing of
  it runs.
- A computed field at a level the schema does not have, or naming a formula no pack defines, is
  refused with the field's id.
- A place with no figure yet shows a gap with the reason (`no oee has been sealed for ... yet`,
  `... is not bound to any formula`), never zero.
- A group that would grow past `max_members` refuses the machine bind that would do it, and says
  which group.
