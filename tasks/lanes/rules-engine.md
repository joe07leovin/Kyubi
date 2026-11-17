# Rules engine, piece 1A0: the frozen contracts
Status: BRIEF (on hold: do not start until the owner has approved docs/designs/rules-engine.md)

Branch: main-work/rules-engine, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-engine.md, then build piece 1A0.`

## Brief
Goal: WANT 2b. Build piece 1A0 of docs/designs/rules-engine.md (specification v1.4, section
16): contracts only, so every later piece adds and nothing that is hashed or stored changes.
That page is the design; where this brief and the page differ, the page wins; say so in Result.
Two crates (owner 2026-11-17): kyubi-rules-lang (schema, parser, checker, units, text view) and
kyubi-rules-engine (runtime, from 1A1); 1A0 creates kyubi-rules-lang and the core contracts.
Covers: log kinds rules (5) and definitions (6); the f64 and Value encodings; every record
of section 8 with its field table and known-answer bytes; site id, window key and the identity
functions of section 4.8; the rule, binding and settings JSON Schemas (2.1, 2.2, 2.3a) with
every reserved key of the 2.1 table refused "not in this version"; canonical YAML and the text
view round-trip (2.5); the rules pack (units keyed by UCUM, attribute units, kind values, state maps; 4.12) in its
own folder, no context change; `site.toml` with the site id and the folders of
logs 5 and 6 (4.8, 9); the `rules` destination capability, label `rules-records`, version `1` (9); the CEL crate confirmed by the dependency scan and a
determinism test (14), or the fallback named. Nothing is written to the raw log. Records 18 to 30 and the new
encodings go in kyubi-core (section 8 says why); the schemas, parser and checker in the new
crate kyubi-rules-lang. Section 18 lists open points for later pieces: do not build them.
Does not cover: the evaluator (1A1), delivery and examples (1A2), 1B, 1C, pieces 2 to 5.
Build on: kyubi-core record.rs, log.rs, gap.rs, reading.rs, the canonical hash encoding (ADR
0002), the `context` capability gate in kyubi-sink-process, kyubi-context mapping (uom_ucum).
What breaks (each needs a test):
- encoding: every record round-trips and matches its known-answer bytes; NaN, infinity and -0
  behave as section 8 says; over-long ids are refused.
- logs: a box with logs 5 and 6 and `site.toml` still starts an older binary on its raw log; a
  package without the `rules` capability never receives a rules-log record.
- keys: two boxes of one site, a thing named `*`, a draft and the live rule, and a binding edit
  each give the keys section 4.8 says (no collision, no split).
- schema: every example in the page validates; unknown keys, YAML traps, reserved keys, bad
  quantity literals, actions on a value rule and unknown UCUM codes are refused with the cause.
- identity: the same inputs give the same keys on any machine; two definitions give two
  result keys and one incident key; a superseding result keeps its key with the next revision.
- units: every unit in the shipped packs resolves; incompatible conversions (bar + Cel, EUR +
  USD) are refused.
- hashes: adding an optional key to the language leaves every existing rule's def_hash
  unchanged (canonical form never writes defaults).
- context: every existing context destination (SQL, Kafka, MQTT) is unchanged and its tests pass.
Code rules (Rust guidelines audit): typed errors that keep their causes; `#[expect(..., reason)]`
instead of `allow`; Debug on public types; `# Errors` and `# Panics` docs; no blocking work on
async workers; one injected clock; no glob or foreign re-exports, one public path per item;
every limit named and explained. No kind, vendor or tag name in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage refuses);
the known-answer tests.

## Result
