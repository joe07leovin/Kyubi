# The ontology on one page (owner reference, 2026-11-28)

One rule: every meaning is a permanent number. Words, languages, tags, files and paths only
point at numbers. A number is never changed and never reused.

```
LAYER 3 · THE PLANT   facts and signed answers about this plant
                      "pump P-10 feeds tank T-12", "tag X is pump P-10"
                      points at numbers; never mints or changes one
LAYER 2 · THE SITE    the site's own words and concepts
                      a word ("Fuellstand") is a label on an existing number, never a new one;
                      a concept only this plant has gets a number in the site's own block;
                      promotion gives it a shared number, the site number is retired with
                      replaced_by, so old answers still resolve
LAYER 1 · SHARED      ONT-001, the same at every site, built from pinned public sources
```

## Layer 1 today (ontology/id-ranges.toml, ONT-001, block 1-65535)

One number space for the whole dictionary: a number alone names exactly one concept, its group
is a property of the concept, not of the range. Groups take the next free numbers, so a group can
appear in more than one run (equipment grew from 150 to 281 after measurements and units were
numbered). No prefixes are needed and none are used.

| Group | Count | Numbers | Main sources |
|---|---|---|---|
| Equipment types | 281 | 1-150, 286-416 | DEXPI, Kyubi, OPC UA companion specs |
| Measurements | 79 | 151-229 | Kyubi, QUDT quantity kinds |
| Units | 56 | 230-285 | QUDT |
| Links | 3 | 417-419 | Kyubi (feeds, drives, attached to) |
| ISA-95 / ISA-88 objects and their links | assigned 2026-11-28 | from 420 | B2MML, BatchML |

Where vs what: the ISA-95 / ISA-88 levels (enterprise, site, area, process cell, unit) are the
site's schema (context/schema), where a thing sits. They are not concepts and have no number.
A batch "runs on" a unit: a link from a numbered concept to a place, not a second meaning of
"unit". OPC UA is a transport and a source of terms, not the ontology.

## Built vs designed
- Built: layer 1 numbers, provenance and licence per concept, labels per language (en, pt, de),
  synonyms on existing numbers, link kinds as concepts, your answers in layer 3 as signed
  evidence.
- Designed, not built: site number blocks, promotion with `promoted_from` and `retired` /
  `replaced_by` (docs/designs/language-packs.md, ids section); link families (physical flow,
  signal, material, information) as a property of each link kind; ISA objects (seed lane).
- Thin today: three link kinds. Contains / measures / actuates / powered by are next with the
  ISA links; "is a" and "has part" are the relationship rules (WANT 2a3a3b), not link kinds.
