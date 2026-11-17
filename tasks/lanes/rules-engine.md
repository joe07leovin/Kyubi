# Rules engine, piece 1A0: the frozen contracts
Status: BRIEF (on hold: do not start until the owner has approved docs/designs/rules-engine.md)

Branch: main-work/rules-engine, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-engine.md, then build piece 1A0.`

## Brief
Goal: WANT 2b. Build piece 1A0 of docs/designs/rules-engine.md (specification v1.1, section
16): contracts only, so every later piece adds and nothing that is hashed or stored changes.
That page is the design; where this brief and the page differ, the page wins; say so in Result.
Two crates (owner 2026-11-17): kyubi-rules-lang (schema, parser, checker, units, text view) and
kyubi-rules-engine (runtime, from 1A1); 1A0 creates kyubi-rules-lang and the core contracts.
Covers: log kinds rules (5) and definitions (6); every record kind and canonical encoding in
section 8 with known-answer tests; the identity functions of section 4.8; the rule and binding
JSON Schemas (2.1, 2.2) with reserved keys refused "not in this version"; canonical YAML and the
text view round-trip (2.5); the unit catalogue format and pack keyed by UCUM (4.12); typed
attributes in context snapshots (2.3); tick sealing by the collector and the destination
capability gate (4.2); the CEL crate confirmed by the dependency scan and a determinism test
(section 14), or the fallback named.
Does not cover: the evaluator (1A1), delivery and examples (1A2), 1B, 1C, pieces 2 to 5.
Build on: kyubi-core record.rs, log.rs, gap.rs, reading.rs, the canonical hash encoding (ADR
0002), the `context` capability gate in kyubi-sink-process, kyubi-context mapping (uom_ucum).
What breaks (each needs a test):
- encoding: every new record round-trips and matches its known-answer bytes; an old binary
  reading a log with the new kinds behaves as the capability gate says (skips, never crashes).
- ticks: 1 s ticks for a month do not slow collection measurably (stress case), and no
  destination without the capability receives them.
- schema: every example in the page validates; unknown keys, YAML traps, reserved keys and
  bad quantity literals are refused with the cause.
- identity: the same inputs give the same keys on any machine; a superseding result keeps its
  key with the next revision.
- units: every unit in the shipped packs resolves; incompatible conversions are refused.
Code rules: as in tasks/lanes/nexo-link.md.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage refuses);
the known-answer tests; the stress case for ticks.

## Result
