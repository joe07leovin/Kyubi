# 012 — Context: measure (generator, public sets, score, gap list)
Status: DONE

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
Commit: tag `task-012-context-measure-r3` (this commit).
Changed (owner r3 #1): data-declared identity/vocabulary comparisons; identity truth is the exact rendered source parent segment, compared through MappingSchema::normalized on both expected and predicted cells. Vocabulary coverage remains only for machine, quantity and units; 32 place/asset coverage entries removed.
Changed (owner r3 #1): abbreviation/second-language identity spellings follow shown segments; full-name typos leave separately shown folders intact. A flat path has no parent place/equipment segment, so those identity cells are unlabelled rather than fabricated. Vocabulary meanings remain world concept IDs.
Changed (owner r3 #2): baseline.json and gaps.txt regenerated; 1565 tags, 6800 labelled / 4155 unlabelled cells. Shipped: 2216 right / 166 wrong / 4418 unsure (844 uncovered); empty: 0 / 0 / 6800 (3272 vocabulary gaps). This corrects measurement, not pre-fill.
PASS: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p kyubi-context-bench -p kyubi-context -p kyubi-bin` — 395 tests, including 16 benchmark tests; rules.md environment, locked/offline.
PASS: regression gives renamed identities 3 right in the correct fields and 2 wrong when place fields are swapped; selected mapping normalization is reused; identity scoring ignores vocabulary coverage. Missing vocabulary coverage still permits correct identity predictions.
PASS: generated identity answers equal shown segments after mess; absent flat parents unlabelled; vocabulary truth unchanged. CLI seed-1 generation twice byte-identical; both score profiles and gaps reproduce committed baselines; no network during build/tests.
PASS: `cargo test -p kyubi-core --test adapter_agnostic` (1); `cargo tree -p kyubi-bin` excludes benchmark. All 25 original context-010/011 fixtures, r2 style files and Rieth files are byte-identical to HEAD. Pre-fill, shipped packs and runtime unchanged.
Problems: none blocking; public keys remain DRAFT for OT review. Owner rules.md/local-demo.ps1 preserved; original Rieth source/hash provenance remains owner/reviewer supplied, unchanged.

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

Verdict: REDO (r2, 2026-11-11). Every Check passes here on f3cc5a2 (fmt, clippy, 390 tests,
adapter_agnostic, tree, seed-1 twice identical). World size, sorts, PADIM set and the 47 wrong
cells are what was asked. One fix, data only:
1. The place answers are not independent of the shipped pack. All four styles spell every place
   the same way, and every spelling is one the shipped naming patterns already match ("Area
   Materials", "Zone Packaging", "Unit 301", "Line 601"), so production_block and workcell
   score 1176/1176 and asset 1064/1176. Give each style its own place and asset naming habits
   as data, written without looking at context/naming: e.g. coded or numeric places, another
   language, building/bay words, no place words at all, and one style with a flat path. Apply
   the mess rates (abbreviation, typo, second language) to places and assets too. A test asserts
   the styles differ in how they spell the same place.
2. Regenerate baseline.json and gaps.txt. Lower place scores are the expected, honest result.
Rieth: left out correctly (source still 403); it returns only if the owner supplies the header row.

Owner note (2026-11-11), Rieth header supplied: the owner downloaded
`TEP_FaultFree_Training.RData` from doi:10.7910/DVN/6C3JR1 (24,678,017 bytes, SHA-256
12d1055b852763fac09ef36bd7c9612a800c8bf7b6f75f344d12119206f9e940). The reviewer read the
data frame's `names` attribute from it: `faultNumber`, `simulationRun`, `sample`, then the 52
process variables `xmeas_1` ... `xmeas_41` and `xmv_1` ... `xmv_11` (consecutive, lower case,
underscore). So fix 3 for r2: add the Rieth set with exactly those 52 names as tags (no path,
no unit, no values; the .RData file is not committed), SOURCE.md with the owner-verified
public-domain terms and this hash. Answer key: the source gives no meanings, so label a cell
only where a published variable description can be cited in SOURCE.md; otherwise leave it
unlabelled. Opaque names scoring unsure is the expected result.

Verdict: STUCK (r3, 2026-11-11; second REDO did not pass, owner decides). Every Check passes
here on ad2c597 (fmt, clippy, 393 tests, adapter_agnostic, tree, seed-1 twice identical), and
Rieth is in correctly (52 names, 3 cited cells, 49 unlabelled). The place and asset scores are
still not a measure, now in the other direction, and the cause is the reviewer's r2 wording:
- The answer for a place or asset is still the canonical coverage term ("Unit 201", "TK-201")
  while the tag shows that style's spelling ("Lager", "S201", "V201"). No guesser can output
  "Unit 201" from "Lager", so area/unit are 0 right and asset is 858 "wrong" where the
  pre-fill returned exactly the name on the tag. 1079 wrong is an artefact; r1's 47 was real.
Recommended decision (one more build, data and scorer only):
1. Places and assets are identities, not vocabulary. Their answer is the spelling that set
   shows (which path segment is the area, the unit, the equipment), compared after the same
   normalisation the mapping uses. Coverage terms apply only to machine, quantity and unit.
2. Keep the r2 styles and Rieth as they are. Regenerate baseline.json and gaps.txt.

Owner decision (r3, 2026-11-11): approved, REDO. Do the two recommended steps above and
nothing else:
1. Place and asset answers = the spelling that set shows for that tag, compared after the
   mapping's own normalisation; the scored question is which path segment is the area, the
   unit and the equipment. A flat-path style has no place answer: leave those cells unlabelled.
   Coverage terms are used only for machine, quantity and unit; remove the place and asset
   entries from coverage.toml. Mess (typo, abbreviation, second language) changes the shown
   spelling, and the answer follows the shown spelling.
2. Keep the r2 styles and Rieth. Regenerate baseline.json and gaps.txt. Tests: a style that
   renames a place still scores right when the pre-fill returns the shown name in the right
   field, and wrong when it puts it in another field. All Checks unchanged.

Review r4 (2026-11-11): Verdict: DONE. Checked 499276a here: fmt, clippy --workspace, 395 tests,
adapter_agnostic, bench absent from kyubi-bin's tree, seed-1 twice identical. Place and asset
are scored against the shown spelling in the right field; coverage is used only for machine,
quantity and unit. Baseline (6800 labelled cells): shipped 2216 right / 166 wrong / 4418 unsure,
empty 0 / 0 / 6800. Pre-fill, packs, ont-001 and the 010/011 goldens are unchanged.
Findings for 2a3a3b/2a3a4 (in gaps.txt, not defects of this task): unit never recognised when
it is not spelled unit/line + number (0 of 882); area 182 of 882; site is never guessed (it
comes from config); all 166 wrong are in the isa51 style, 127 of them the equipment name;
machine kind 82 of 1176. Public keys stay DRAFT until the OT review in 2a3a4.
