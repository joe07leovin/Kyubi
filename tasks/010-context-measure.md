# 010 — Context: measure the dictionary (generator, public sets, score)
Status: BRIEF

## Brief
Goal: WANT.md Next #2a3a. Score any dictionary (ONT-001 today, or none at all) against ground truth
that does not come from it: a deterministic generator over independent world files, plus licence-clear
public sets. Baseline + gap list come out. Measure only: no ontology or pre-fill behaviour changes.
Change:
1. New crate `kyubi-context` (no protocol, reads only files it is given). Injected, small traits:
   `Suggester` (browse names, tag name, unit -> map field -> value) and the dictionary as data. The
   `Prefill` adapter lives in kyubi-bin (composition root). An empty dictionary is valid input.
2. World files `context/world/*.toml`, independent of ONT-001: equipment and signal concepts (stable
   ids), units, which signals equipment has, naming habits. Styles `context/styles/*.toml` (ISA-5.1,
   Siemens DB, Rockwell, Honeywell-style: templates, abbreviations), mess `context/mess.toml`
   (abbreviation, typo, second language, missing unit, duplicate, spare/diagnostic rates). All
   discovered from their folders; plant size from the command or a config TOML. Same seed + files ->
   byte-identical output.
3. Each set (generated or public) = `tags.csv` + `answers.csv` in world concept ids + SOURCE.md.
   Scored fields come from `context/score.toml`, not from a Rust struct.
4. Coverage file per dictionary (`context/coverage/<dictionary id>.toml`): world concept -> term. A
   concept with no term counts as a gap, never as wrong. Missing file = everything uncovered.
5. Public sets in `context/public/<set>/` (discovered, not listed in code), each with licence/NOTICE:
   Tennessee Eastman (Rieth, public domain), OPC Foundation UA-Nodeset sample (MIT), MS
   iot-edge-opc-plc (MIT), DEXPI TrainingTestCases (CC BY 4.0) only if it has instrument tags, else
   say so in Result. ≤ ~300 tags each; answer keys marked DRAFT (OT review in 2a3a2). Never
   SWaT/WADI, HAI, BATADAL. Files committed; no network at build or test time.
6. Scorer: right / wrong / unsure per field, per set, per style; gap list = uncovered concepts plus the
   tokens behind wrong/unsure, ranked by count. JSON + short text table.
7. CLI `kyubi context generate --seed N --out DIR` and `kyubi context score --set DIR... [--dictionary
   FILE | --empty] [--json]`. Commit `context/baseline.json` (ONT-001 and empty) and `context/gaps.txt`.
Don't: edit ont-001.json or pre-fill behaviour, editions/lock/gate (2a3a2), weights (ADR 0017 step 6), ML,
network, web/TUI. Note in Result (don't fix) any hardcoded vocabulary found in pre-fill. No partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy -p kyubi-context -p kyubi-bin --all-targets -- -D warnings`
- `cargo test -p kyubi-context -p kyubi-bin` covering: two runs byte-identical; a new style, world file
  and public set in a temp dir are used with zero code edits; empty dictionary scores 0 right, all
  gaps, no error; scorer counts on a hand-made 5-row case; each public set has SOURCE.md + licence
- generate `--seed 1` twice -> `diff -r` empty; `kyubi context score` reproduces `context/baseline.json`
- `cargo test -p kyubi-core --test adapter_agnostic` passes; `git grep -n -i "ont-001" crates/kyubi-context` empty

## Result

## Review
