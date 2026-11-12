# 013 — Context: split the exam, fill the gaps (draft packs)
Status: BUILT

## Brief
Goal: WANT.md Next #2a3a3a. Prove the measure-then-improve loop: draft packs raise the score on
sets nobody studied, and wrong does not go up. Shipped packs and behaviour stay as they are.
Change, in this order:
1. Unseen sets first, before reading any gap list: add at least one new world file and two new
   styles under `context/bench/unseen/` (own place, asset and signal naming habits, written
   without looking at context/naming or ont-001), generated with another seed. `score.toml`
   declares each set's role (study / unseen) as data; existing sets and public sets are study.
2. Scorer: totals per role, field, set and style. Gap tokens and concepts are printed for study
   sets only; for unseen sets only counts. A test asserts gaps.txt has no unseen token.
3. Draft profile `context/bench/packs/draft/` selecting the shipped packs plus new draft files:
   a draft naming pack in `context/naming/` and a draft dictionary in the ont-001 format, both
   marked DRAFT in a header comment. From the study gap list only, add: missing machine kinds
   and abbreviations, measures (alarm, state, setpoint, running, fault ...), units, and the
   ways a plant spells an area and a process unit. No word copied from an unseen file.
4. Never edit `context/naming/industrial.toml`, `ontology/ont-001.json`, the schema packs or
   pre-fill code. If a gap needs code (e.g. the isa51 equipment-name errors), say so in Result.
5. Commit baseline.json and gaps.txt with three profiles (shipped, draft, empty) by role.
Don't: dictionary grammar (2a3a3b), editions/lock (2a3a4), weights (2a3a4b), making the draft
packs a default anywhere in kyubi-bin, changing generator truth or study answers. No partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-context-bench -p kyubi-context -p kyubi-bin`
- (owner decision 2026-11-12, replaces the first gate) On unseen sets, draft vs shipped: right
  is higher for machine and quantity; wrong is not higher in total (one field may rise by at most 1).
  Same on study sets, where no field's right may drop. production_block and workcell
  need no gain. If this cannot be met without reading unseen files, stop and report the
  numbers; do not tune against unseen.
- shipped and empty profiles on the study sets reproduce the 012 numbers exactly (2216 / 166 /
  4418 and 0 / 0 / 6800); `generate` twice with the same seed -> `diff -r` empty
- 010 and 011 goldens byte-identical; `cargo tree -p kyubi-bin` does not list the bench
- `cargo test -p kyubi-core --test adapter_agnostic` passes

## Result
Commit: tag `task-013-context-fill-gaps` (this commit).
Changed: data-defined input roles/seeds/profile selection, per-role/field/set/style counts, study-only gap evidence, generator/CLI role selection and directory/metadata checks. A third role with only directory/seed/gaps=false works without code edits; unseen tokens/concepts are excluded from gap output.
Draft: opt-in DRAFT naming and ont-001-format dictionary from study evidence. Area/unit definitions preserve every shipped pattern, nearest and other field strategy, appending literal study words only. No pre-fill, shipped naming, ont-001, schema or kyubi-bin default changes.
Study shipped→draft: 2216/166/4418 → 2788/163/3849 (right/wrong/unsure). Right: machine 82→110, quantity 721→1032, units 476→556, area 182→248, unit 0→87, asset 755→755. No field loses right or gains wrong.
Unseen shipped→draft: 948/25/2285 → 1413/15/1830. Machine right 0→378, quantity 290→378; asset wrong 0→1 is the sole field increase, within the approved allowance. Frozen inputs, dictionary, seed 731 and words unchanged; no tuning after evaluation.
PASS: cargo fmt --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test -p kyubi-context-bench -p kyubi-context -p kyubi-bin — 399 tests, including 20 bench tests; rules.md environment, locked/offline, TEMP/kyubi-013-final-*.log.
PASS: cargo test -p kyubi-core --test adapter_agnostic (1); cargo tree -p kyubi-bin excludes bench; 17 context-010/011 goldens byte-identical, 8 shipped files Git-normalized unchanged, 8 generated study CSVs byte-identical to pre-013 capture. Study shipped/empty exactly reproduce 012 totals.
PASS: same-seed CLI bytes, all three role-aware baseline profiles and gaps reproduce; role privacy, arbitrary added role, conflicting metadata and additive-pack invariants tested. Unseen SHA-256s remain 618c4f72… / 77a6022a… / d6e0707e… / c86423ee…; dictionary 1ef768fa… unchanged; final additive naming 06c80a71b21a36de19b372853b215ebcf231f2929ff62a1179c93dca3790a15b frozen before evaluation.
Limits: all additions remain DRAFT. This fixture's machine words overlap study, so its machine gain is not independent generalisation proof; reviewer-held results were not rerun here. ISA equipment-name/analytic-code ambiguities and setpoint-as-sort still need later code/grammar work. Public answer keys await OT review; approved single unseen asset error remains visible.

## Review
Verdict: REDO r2 (2026-11-12). Stopping was right again; the per-field gate was mine and too strict.
Reviewer-held set (brewery world, 2 styles, seed 4099, never in the repo; role added as data, zero
code edits): shipped 826 / 35 / 1613, draft 908 / 35 / 1531. Quantity 195→243, units 148→182,
machine 114→114, no field's wrong higher. Your unseen world shares its machine words with the
study world, so its machine gain is not independent proof; the quantity and unit gains are. Fixes:
1. Study regression you did not report: production_block right 182→66. The draft `area` and `unit`
   fields replace the shipped ones. The draft must only add: keep every shipped pattern and
   `nearest` for both fields and append the literal words. Study production_block right >= 182.
2. Gate (owner to confirm): wrong not higher in total per role; a single field may rise by at
   most 1. No field's right may drop on study. Then run every Check, set BUILT, commit.
