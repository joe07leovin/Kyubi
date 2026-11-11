# 012 — Context: measure (generator, public sets, score, gap list)
Status: BRIEF

## Brief
Goal: WANT.md Next #2a3a3. Score schema + naming + dictionary together (shipped, or all empty)
against answers that come from none of them. A baseline and a gap list come out. Measure only.
Change:
1. New crate `kyubi-context-bench` with its own binary; never a dependency of kyubi-bin and not
   in any shipped package. It runs the real `kyubi-context` pre-fill with injected packs.
2. World files `context/bench/world/*.toml`, independent of every pack and of ont-001: equipment
   and signal concepts (stable ids), units, which signals equipment has. Styles
   `context/bench/styles/*.toml` (ISA-5.1, Siemens DB, Rockwell, Honeywell-like: templates,
   abbreviations) and `mess.toml` (abbreviation, typo, second language, missing unit, duplicate,
   spare/diagnostic rates). All discovered from folders; plant size from the command or a TOML.
   Same seed + files = byte-identical output.
3. A set (generated or public) = `tags.csv` + `answers.csv` in world concept ids + `SOURCE.md`.
   Scored fields come from `context/bench/score.toml`, not from a Rust struct.
4. Coverage file per pack set: world concept -> pack term. A concept with no term is a gap,
   never wrong. Missing file = everything uncovered.
5. Public sets in `context/bench/public/<set>/` (discovered), each with licence and source:
   Tennessee Eastman (Rieth), OPC Foundation UA-Nodeset sample, MS iot-edge-opc-plc, DEXPI only
   if it has instrument tags. Tag lists only, <= ~300 tags each, answer keys marked DRAFT (OT
   review is 2a3a4). Verify each licence at its source and record it; if unclear or unreachable,
   leave the set out and say so in Result. Never SWaT/WADI, HAI, BATADAL. Files committed; no
   network at build or test time.
6. Scorer: right / wrong / unsure per field, per set, per style; gap list = uncovered concepts
   plus the tokens behind wrong/unsure, ranked by count. JSON + a short text table.
7. Commands `generate --seed N --out DIR` and `score --set DIR... [--packs DIR | --empty]
   [--json]`. Commit `context/bench/baseline.json` (shipped packs, and all empty) and `gaps.txt`.
Don't: change pre-fill behaviour, packs or ont-001; dictionary grammar (2a3a3b), editions/lock
(2a3a4), weights (2a3a4b), ML, web/TUI. No world, style or set name in code. No partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-context-bench -p kyubi-context -p kyubi-bin` covering: two runs
  byte-identical; a new style, world file and public set in a temp dir are used with zero code
  edits; all-empty scores 0 right, all unsure, no error; scorer counts on a hand-made 5-row case;
  every public set has SOURCE.md + licence
- `generate --seed 1` twice -> `diff -r` empty; `score` reproduces the committed baseline.json
- `cargo tree -p kyubi-bin` does not list kyubi-context-bench; 010 and 011 goldens unchanged
- `cargo test -p kyubi-core --test adapter_agnostic` passes

## Result

## Review
