# What Kyubi's maths says about each reading

Kyubi now checks every reading as it is sealed and says, in sealed results of its own, what it
found. Three kinds of result, all of them by exception (a clean reading produces nothing):

- **ReadingVerdict** (fast checks): bad quality from the source, a reading outside its unit's
  range (a level above 100 %), outside its declared limits or far outside the span learnt so
  far, a gap far from the tag's own pace, a spike (one reading far from the running level).
  One verdict per run of readings with the same findings, naming the run's first and last
  record. It is provisional: the first readings of a real step look like spikes until the change
  is seen.
- **ChangeOnset** (change detection): a level (or, for a counter, a pace) that moved and stayed;
  up or down, at the record where it began. The naming clues use these onsets for who moved
  first and how long after.
- **SpectrumVerdict** (fast tags only, sampled at 100 Hz or faster): the strongest frequency
  in the last window and its share of the power, naming the window's first and last record.
  Swept on schedule and whenever a change begins.

## Try it

From the repository root:

```sh
cargo test -p kyubi-profiler maths
cargo run --release -p kyubi-profiler --example maths_load
```

The tests feed known signals: white noise raises nothing; a single spike gives one
ReadingVerdict with `SPIKE` naming its record and no change; a step gives one ChangeOnset up
at the step; a 50 Hz tone sampled at 1 kHz gives SpectrumVerdicts at 50 Hz (within one bin)
naming 256-reading windows. The example prints the cost per reading and the memory per tag.

## Settings

- `config/naming-evidence.toml`, `[profiler.checks]`: `spike_deviations` (also the most one
  reading adds to the change sums), `rate_factor`, `range_margin`.
- `config/maths.toml`: `max_results`, `max_runs`, and `[units]`: each unit's possible range.

## What goes wrong

- **A step shows a spike first.** Expected: the verdict is provisional; the ChangeOnset that
  follows says it was a step.
- **No SpectrumVerdict.** The tag is slower than 100 Hz (the pattern pack's `fast` rung decides)
  or its first window is not full yet.
