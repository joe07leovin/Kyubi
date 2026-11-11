# 013 — Context: split the exam, fill the gaps (draft packs)
Status: BRIEF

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
- On unseen sets, draft vs shipped: right is higher for machine, quantity, production_block
  and workcell; total wrong is not higher. Same on study sets. If this cannot be met without
  reading unseen files, stop and report the numbers; do not tune against unseen.
- shipped and empty profiles on the study sets reproduce the 012 numbers exactly (2216 / 166 /
  4418 and 0 / 0 / 6800); `generate` twice with the same seed -> `diff -r` empty
- 010 and 011 goldens byte-identical; `cargo tree -p kyubi-bin` does not list the bench
- `cargo test -p kyubi-core --test adapter_agnostic` passes

## Result

## Review
