# 012 — Context: measure (generator, public sets, score, gap list)
Status: REDO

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
Commit: tag `task-012-context-measure` (this commit).
Changed: standalone offline benchmark; discovered world/styles/public sets; configurable fields/coverage; real injected pre-fill; deterministic generator, scorer, baseline and ranked gaps. No runtime/pack/ontology edits.
Baseline: 615 tags, 1075 labelled cells; shipped 441 right / 0 wrong / 634 unsure (212 uncovered); empty 0 / 0 / 1075. Unlabelled cells excluded; public labels DRAFT.
PASS: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings` (locked/offline, rules.md environment).
PASS: `cargo test -p kyubi-context-bench -p kyubi-context -p kyubi-bin` — 385 tests; final benchmark rerun — 8 tests including CLI generate/score byte reproduction, independent noise/duplicate truth, discovery and exact five-row counts.
PASS: `cargo test -p kyubi-core --test adapter_agnostic`; `cargo tree -p kyubi-bin` excludes benchmark; release workflow/package inputs remain unchanged.
PASS: all 17 context-010/011 fixture files byte-identical to HEAD; CLI seed-1 runs identical and both score profiles reproduce baseline.json; gaps.txt reproduction tested.
Sources: 248 OPC Foundation DI variables + 13 Microsoft boiler variables (MIT); 6 DEXPI instruments (CC BY 4.0); pinned provenance/licences included; 55 DRAFT public answer cells, no network in build/tests.
Problems: Rieth omitted: primary Harvard Dataverse DOI 10.7910/DVN/6C3JR1 returned HTTP 403 / robot challenge, so licence could not be verified. No pre-fill tuning or accuracy claim; OT review remains 2a3a4.

## Review
Verdict: REDO (r1, 2026-11-11). Every Check passes here on c48be5f: fmt, clippy, 387 tests,
adapter_agnostic, bench absent from kyubi-bin's tree, seed-1 twice identical. The tool is right
(real pre-fill, nothing named in code); keep it. The exam is too thin to drive edition 1:
1. Place is not measured. Every generated path is the fixed word "Area" and only machine,
   quantity and unit are scored, so the schema is not scored (WANT 2a3a3). The world gets a
   place hierarchy as data (levels and names independent of any pack); styles render it into
   path and name; answers and score.toml include the place fields and the equipment name.
2. The world is 5 machines with 2 signals each. Grow it as data to at least 12 machine and 12
   quantity concepts with realistic signal sets, including setpoints, states, alarms and
   instrument-tag naming, so the gap list is not dominated by `pv`.
3. ua-di's 46 labelled cells are all device metadata. Add one process nodeset from the same
   pinned OPC Foundation revision (process readings, <= 300 tags, DRAFT key). Rieth stays out
   unless its licence can be verified. Regenerate baseline.json and gaps.txt; Checks unchanged.

Owner note (2026-11-11): Rieth licence verified by the owner in a browser at the Dataverse page
(doi:10.7910/DVN/6C3JR1). Its terms dedicate the work to the public domain (copy, modify,
distribute for any lawful purpose, no permission needed), with no warranty and no implied
endorsement by Pacific Science & Engineering Group. So fix 3 changes: add Rieth as a public set.
- Tag list only: the 52 process-variable column names (columns 4-55), exactly as in the source;
  no values. Try the Dataverse API for the file metadata; if the exact names cannot be read
  from the source, leave the set out and say so. Do not type them from memory.
- SOURCE.md records the terms above as owner-verified on this date, with no endorsement wording.
- Answer key DRAFT, written from the published variable descriptions, not from any pack.
- Expected and fine: opaque names score unsure. The set is there to prove unsure, never wrong.
