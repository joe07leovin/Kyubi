# Lane: seed-ontology — a base seed ontology from public data (edit on the laptop, build on the Mac mini)

Why: Kyubi proposes kinds, parts and relations and checks the knowledge graph against the ontology. Today's seed
(ontology/ont-001.json, v0.1) has 12 classes and draft rules for tank and vessel only. Build a real base from public data.
ont-001 stays the single source: the same file shape (classes with parent and synonyms, signal properties, units,
must_have / can_have / cannot_have / parts per ADR 0017), extended with per-entry provenance.

## Steps, one branch: main-work/seed-ontology
1. Licence table first (docs/designs/seed-ontology.md): for each candidate source, its licence, what may be copied,
   the attribution required, and the URL. Verify each from the source itself. Candidates: the DEXPI equipment class
   library; CFIHOS reference data; the POSC Caesar / ISO 15926 reference data library; OPC UA companion-spec nodesets
   (Pumps, Machinery, …: what each machine type reports); QUDT (units, quantity kinds); Wikidata (labels, synonyms).
   ISO 14224 and IEC 81346 are paywalled: name them as references only, never copy their text.
   Push the table and STOP for the architect's OK before importing anything.
2. A repeatable import tool under tools/seed_ontology/: fetch pinned versions (digest-checked), map to ont-001's
   shape, merge and de-duplicate across sources (one class, many synonyms), and record provenance per entry
   (source, source id, version, licence). Same input, same output.
3. Rules: every imported part or relation rule ("tank can have agitator", "tank must not have reactor") is
   `draft` (warns only) until an OT engineer confirms it. Never invent a rule a source doesn't state.
4. A report in the doc: counts per source, conflicts and how they were resolved, entries dropped for licence.
5. Tests: a deterministic import; bounded on hostile input (huge or cyclic hierarchies, bad units); ont-001 still
   loads in Kyubi; the existing ontology tests pass.

## Rules (rules.md applies in full)
- Edit only in C:\Users\User\Documents\ChatGPT\kyubi-seed. Builds and tests run on the Mac mini:
  `powershell -ExecutionPolicy Bypass -File mini-check.ps1`.
- No source data whose licence is unclear. No plant names or data from any real site.
- No tool or vendor names in branches or commits.

## Proof (paste to the architect)
The licence table (step 1); then the counts report, the tests, and the mini check passed with its crate count.
Push: `git push origin main-work/seed-ontology`.
