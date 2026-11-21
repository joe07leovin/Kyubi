# Maths engine, rows 1-3: fast checks, change detection, spectrum sweeps
Status: BRIEF (owner-approved via reviewer 2026-11-21; the rest of the matrix comes later)

Branch: main-work/maths-engine, from main. Never push to main.

## Why
docs/designs/naming-evidence.md draws the profiler: a floor for every tag, a two-sided CUSUM
whose onsets feed the event clues (order, delay), and an FFT sweep for fast tags on schedule or
on a CUSUM shift. They run, but their verdicts live only inside the profiler: nothing is
sealed, so no other part (rules, screens, the engine bus R1 is building) can cite them.

## Covers / does not cover
Covers, per tag, constant memory, CPU only, limits in settings:
1. Fast checks on every reading: quality, units, rate, range, spikes; a provisional verdict per
   run of readings with the same findings, sealed with the run's first and last record.
2. Change detection: the existing CUSUM; each onset becomes a sealed result too, and keeps
   feeding the event clues (order, delay) unchanged.
3. Spectrum sweep: the existing FFT on fast tags, scheduled or on a CUSUM shift; its verdict
   (strongest frequency, share of power) names the sealed window it swept (first and last
   record, times).
Shaped for the engine bus (subscribe to changes, own state plus checkpoint, sealed results of
its own kinds, a Look read side, a declared budget) without depending on R1's code.
Not here: the matrix rows after 3; wiring the results into a log (the bus); per-site unit packs
beyond a units table in settings.

## Build on
kyubi-profiler (Profiler, spectrum, the shared follower `read::Feed`), its settings in
config/naming-evidence.toml, the event clues of kyubi-context (onsets), named record kinds and
`KindOwner` (core split: a named kind needs no row in config/kinds.toml).

## Build (each step pushed)
1. Row 1: `Profiler::observe_at` returns what it found for the reading (findings flags, an
   onset, a sweep); quality is the reading's source quality; units from a units table in
   settings (a tag's unit declared by the caller); rate against the tag's own pace; range against
   declared limits or the learnt span with a margin after warm-up; a spike is a single reading
   far from the running level (in deviations, a setting). `Maths` (new module) feeds envelopes,
   keeps one open run per tag and closes it into a `ReadingVerdict` when its findings change.
2. Row 2: `ChangeOnset` (tag, record, time, up or down) for every onset.
3. Row 3: `SpectrumVerdict` (tag, first/last record and time of the window, strongest
   frequency, share) for every sweep; the sweep ring keeps each sample's record and time.
4. Records `MathsRecord` (named kinds ReadingVerdict, ChangeOnset, SpectrumVerdict) with
   `owners()`, as kyubi-rules-contract does, in kyubi-profiler; a Look read side; a declared
   budget; a checkpoint (the last record fed; state rebuilt from the log, as the trend side).
5. Proof: tests with a step, a spike, a 50 Hz tone sampled at 1 kHz and white noise (no false
   alarm at the shipped thresholds); load per tag measured in release (example), in Result.

## What breaks (rules 14)
Noise must not alarm; a flood of readings costs a fixed amount per reading; memory per tag is
fixed and accounted; a refused reading is counted, never a crash.

## Don't
Touch kyubi-core or the contract crates; a second CUSUM, FFT or follower; depend on R1.

## Check
`python3 tools/affected.py`; crate tests; load example; tutorial.

## Result
