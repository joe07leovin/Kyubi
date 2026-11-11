# 010 — Context: measure the dictionary (generator, public sets, score)
Status: BRIEF

## Brief
Goal: WANT.md Next #2a3a. A deterministic tag-list generator plus licence-clear public sets, each with
an answer key; the existing mapping pre-fill is scored against them; a baseline and a gap list for
today's ONT-001 come out. Measure only: no ontology or pre-fill behaviour changes.
Change:
1. New crate `kyubi-context` (no protocol, no I/O beyond files it is given): generator, scorer, report.
   A small `Suggester` trait (tag names, tag name, unit -> guess); the adapter over core `Prefill`
   lives in kyubi-bin (composition root). Later suggesters score with the same harness, unchanged.
2. Generator: builds a plant from the given ontology (areas, units, equipment per class, signals from
   must_have/can_have, units from the units table), then renders tag names, browse paths,
   descriptions and units through style files. Styles in `context/styles/*.toml` (ISA-5.1,
   Siemens DB symbol, Rockwell tag, Honeywell-style point; templates and abbreviations as data),
   mess rates in `context/mess.toml` (abbreviation, typo, second language, missing unit, duplicate,
   spare/diagnostic tags). Same seed + ontology + files -> byte-identical output. No hardcoded styles,
   sizes or rates; plant size comes from the command or a config TOML.
3. Output per set: `tags.csv` (browse path, tag name, description, unit) and `answers.csv` (area, unit,
   equipment, equipment_class, measures, eng_units, ignore) — the TagGuess fields.
4. Public sets in `context/public/<set>/` with tags.csv, answers.csv, SOURCE.md (URL, licence, retrieval
   date) and the licence/NOTICE text: Tennessee Eastman (Rieth, Harvard Dataverse, public domain), OPC
   Foundation UA-Nodeset sample (MIT), MS iot-edge-opc-plc node names (MIT), DEXPI TrainingTestCases
   (CC BY 4.0) only if its files carry instrument tags — otherwise leave it out and say so in Result.
   At most ~300 tags each. Answer keys are DRAFT (header line), OT engineer review in 2a3a2.
   Never SWaT/WADI, HAI or BATADAL. No downloads at build or test time: files are committed.
5. Scorer: per field and overall right / wrong / unsure (blank guess), per set and per style; gap
   list = tokens behind wrong or unsure guesses, ranked by count. Report as JSON + a short text table.
6. CLI: `kyubi context generate --seed N --out DIR [--size ...]` and `kyubi context score --set DIR...
   [--json]`. Commit `context/baseline.json` (score of today's seed over the generated default set and
   every public set) and `context/gaps.txt`.
Don't: edit ont-001.json or mapping_prefill/suggest behaviour, editions/pins/lock (2a3a2), evidence
weights (ADR 0017 step 6), score gate on promotion (2a3a2), ML, network access, web/TUI. Don't stop at a
partial slice.
Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy -p kyubi-context -p kyubi-bin --all-targets -- -D warnings`
- `cargo test -p kyubi-context -p kyubi-bin`; tests cover: determinism (two runs byte-identical); a new
  style file in a temp dir is used with zero code edits; every answers.csv value is a term of the given
  ontology; scorer counts on a hand-made 5-row case; each public set has SOURCE.md and its licence text
- `kyubi context generate --seed 1 --out A` twice -> `diff -r` empty; `kyubi context score` reproduces
  `context/baseline.json` exactly
- `cargo test -p kyubi-core --test adapter_agnostic` still passes

## Result

## Review
