# Maths engine, rows 1-3: fast checks, change detection, spectrum sweeps
Status: BUILT (owner-approved via reviewer 2026-11-21; the rest of the matrix comes later)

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

## Decisions taken as the safer option
- Rows 2 and 3 already ran inside the profiler (CUSUM, FFT sweep on schedule or on a shift);
  they are reused, not rewritten: this lane makes their findings results (no second CUSUM/FFT).
- One reading adds at most `spike_deviations` to the change sums: a lone spike stays a spike
  (row 1) instead of becoming a false change; a real step is seen from its second reading.
  The shipped naming tests pass unchanged with it.
- Kinds are named kinds owned by kyubi-profiler (`maths::owners()`), as kyubi-rules-contract owns
  its kinds; no row in config/kinds.toml, no change to kyubi-core. Registering the owner at the
  composition root and sealing the results in a log is the engine bus's (R1) step.
- Checkpoint is the last record taken; the per-tag state is rebuilt from the log on restart, as
  every read side here (trend, flows): no state file to trust or migrate.
- Units: a reading carries no unit; a tag's unit is declared by its caller (from the mapping)
  and checked against `[units]` in config/maths.toml.
- The sweep keeps each sample's record and time (20 bytes a sample instead of 4) so a verdict
  names its sealed window; the cost is in the memory budget.

## Result

| Commit | What |
|---|---|
| 894aab40 | brief |
| e63c5f2a | rows 1-3: `Profiler::observe_at` -> `Outcome` (findings, onset, sweep window); `maths::Maths` (Feed, take, look, budget, checkpoint); `MathsRecord` named kinds; config/maths.toml, `[profiler.checks]` |
| (this) | load example, tutorial 038, Result |

| Known signal (shipped settings) | Detected |
|---|---|
| white noise, 20,000 readings | nothing (no verdict, no onset) |
| one spike (50 deviations) | one ReadingVerdict `SPIKE`, 1 reading, naming its record; no onset |
| step +50 deviations | one ChangeOnset up within 2 records of the step |
| 50 Hz tone at 1 kHz | SpectrumVerdicts at 50 Hz (within 3.9 Hz, one bin), share > 0.8, 256-record windows |
| bad quality x3, 120 %, over declared limit, 10 s gap | one verdict each (`BAD_QUALITY` 3 readings, `OUT_OF_UNIT`, `OUT_OF_RANGE`, `OFF_RATE`) |
| records | seal and read back as named kinds; a result without a tag is refused |

| Load (release, this container) | Result |
|---|---|
| one slow tag, rows 1+2 | 8.1 M readings/s (124 ns each) |
| 20,000 tags, rows 1+2 | 2.6 M readings/s (384 ns each); 493 bytes per tag |
| one fast tag at 1 kHz, rows 1-3 | 6.6 M readings/s (153 ns each); 245 sweeps per 1 M readings; ~5.8 KB per fast tag |
| one sweep (256 samples) | 5.1 us |

| Affected run (head 04da35c0, 235 s) | Result |
|---|---|
| scope | 10 files, 1 touched, 12 affected |
| fmt, clippy, architecture | ok |
| tests | only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
