# Strict YAML for every file a person edits (known holes 15d)
Status: BUILT 2026-11-23, waiting for review (owner-approved via the reviewer)

Branch: main-work/strict-yaml, from origin/main. Never push to main.

## Target
One loader for every file a person may edit (packs, grammars, formulas, schemas): strict YAML
or TOML into the same model; duplicate keys refused; plain-word errors at a line and column;
size and depth limits from settings; existing packs read the same both ways; hostile YAML
refused.

## Design (decisions, the safer option)
| # | Decision |
|---|---|
| 1 | One crate, `kyubi-strict`: both forms are read into one model (text, lists, tables, each with where it was written), then into the file's own types by one reader. A value is text until its field asks for a number or a flag: `no`, `1e3`, `08`, `~` stay text in a text field; a number field reads `08` as 8; a flag takes only `true` or `false`. |
| 2 | YAML subset: one document; no anchors, aliases, tags or merge keys (refused by name, before anything is expanded: no billion laughs); a key twice refused at its line. |
| 3 | Limits are settings (`strict.toml`: bytes, depth, longest value, values in all). |
| 4 | Wired through the loaders a person's files pass: grammar packs (`<name>.yaml` before `.toml`), generator packs (`pack.yaml` before `pack.toml`), formula packs (`*.yaml`, `*.yml`, `*.toml`), the context packs (schema, naming, patterns, units: one `pack_files::load`), deploy packs and starters. TOML files stay as they are and read as before. |
| 5 | Writing back: `to_yaml` quotes every value and `to_toml` writes every value as text, so either reads back into the same model; this is how the contract tests convert every shipped pack. |
| 7 | The context crate may take `kyubi-strict` only because it is a leaf (no workspace dependency); the architecture test says both. |
| 6 | Not moved yet: the rules language keeps its own strict YAML reader (it already refuses anchors, tags, merge keys and duplicate keys within its limits) and settings files (`*.toml` of the program's own settings, not packs) stay TOML. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| `kyubi-strict` and its wiring into the pack loaders | strict 4 ok (text stays text, number and flag fields read as asked, YAML and TOML one model, written back either way the same; wrong types said with line and column; anchors, aliases, tags, merge keys, duplicate keys, two documents, broken YAML refused by name with where; billion laughs, 100-deep nesting in YAML and TOML, a 2,000-byte value, 600 values, an oversized file refused within the limits); every shipped pack read the same from TOML and from strict YAML: grammars (syntax), formula packs, generator packs (the same generated files byte for byte), schema, naming, pattern and unit packs, deploy packs and starters | this |
